//! Behaviour of the shared native components (UI-003), toolkit-free: what
//! a view shows when it has nothing to show, which toolbar items fit,
//! how a splitter moves under the keyboard, which rows and columns of a
//! list or grid are drawn, and the shape of progress and badges. The egui
//! drawing is in `apps/desktop/src/components.rs`; nothing here holds
//! service logic or state a model does not own.

use std::ops::Range;

/// What a view shows in place of its content (U2): it is loading, it has
/// nothing, it failed, or it cannot work here. Every state names a way
/// forward where there is one: a command the person can run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewState {
    /// Work in progress: what is being loaded.
    Loading { what: String },
    /// Nothing to show, and why; optionally a command that fills it.
    Empty {
        message: String,
        action: Option<Action>,
    },
    /// It failed: what happened and a way forward.
    Error {
        message: String,
        action: Option<Action>,
    },
    /// It cannot work here (no folder, restricted mode, a tool missing):
    /// the reason, and what would make it available.
    Unavailable {
        reason: String,
        action: Option<Action>,
    },
}

/// A command a state offers: its id in the command registry and the
/// button's label. Components never run anything themselves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    pub command: String,
    pub label: String,
}

impl Action {
    pub fn new(command: &str, label: &str) -> Self {
        Self {
            command: command.into(),
            label: label.into(),
        }
    }
}

impl ViewState {
    /// The kind, as a screen reader hears it before the message.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Loading { .. } => "Loading",
            Self::Empty { .. } => "Empty",
            Self::Error { .. } => "Error",
            Self::Unavailable { .. } => "Unavailable",
        }
    }

    /// The text shown, without the kind.
    pub fn message(&self) -> String {
        match self {
            Self::Loading { what } => format!("Loading {what}…"),
            Self::Empty { message, .. }
            | Self::Error { message, .. }
            | Self::Unavailable {
                reason: message, ..
            } => message.clone(),
        }
    }

    /// The accessible description: kind and message, so that an error is
    /// not announced like an empty list.
    pub fn announcement(&self) -> String {
        format!("{}: {}", self.kind(), self.message())
    }

    pub fn action(&self) -> Option<&Action> {
        match self {
            Self::Loading { .. } => None,
            Self::Empty { action, .. }
            | Self::Error { action, .. }
            | Self::Unavailable { action, .. } => action.as_ref(),
        }
    }
}

/// A toolbar item for the overflow layout: its width and priority
/// (higher stays longer). The first item has the lowest index.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    pub width: f32,
    pub priority: u8,
}

/// Which toolbar items are shown and which go into the overflow menu.
/// Both keep the items' order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Overflow {
    pub shown: Vec<usize>,
    pub hidden: Vec<usize>,
}

/// Fit items into `available` points with `gap` between them. When they
/// do not all fit, an overflow button `more` wide is reserved and the
/// lowest-priority items (the last of equal priority first) move into
/// its menu until the rest fit. Nothing overlaps: an item that does not
/// fit on its own is hidden too.
pub fn overflow(items: &[Fit], available: f32, gap: f32, more: f32) -> Overflow {
    let total = |ids: &[usize]| -> f32 {
        let widths: f32 = ids.iter().map(|&i| items[i].width).sum();
        widths + gap * ids.len().saturating_sub(1) as f32
    };
    let all: Vec<usize> = (0..items.len()).collect();
    if total(&all) <= available {
        return Overflow {
            shown: all,
            hidden: Vec::new(),
        };
    }
    // Drop order: lowest priority first, later items before earlier ones.
    let mut order = all.clone();
    order.sort_by_key(|&i| (items[i].priority, std::cmp::Reverse(i)));
    let room = (available - more - gap).max(0.0);
    let mut shown = all;
    let mut hidden = Vec::new();
    for i in order {
        if total(&shown) <= room {
            break;
        }
        shown.retain(|&s| s != i);
        hidden.push(i);
    }
    hidden.sort_unstable();
    Overflow { shown, hidden }
}

/// Keys a focused splitter answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitKey {
    /// Arrow towards the panel's growing side.
    Grow,
    Shrink,
    /// With Shift: a large step.
    GrowMore,
    ShrinkMore,
    /// Home and End.
    Min,
    Max,
}

/// A splitter between a panel and the editors: the panel's size and its
/// range. Steps are in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Splitter {
    pub size: f32,
    pub min: f32,
    pub max: f32,
}

/// A keyboard step (the WebView workbench's `Splitter.tsx`), and a large
/// one (Shift).
pub const SPLIT_STEP: f32 = 16.0;
pub const SPLIT_STEP_LARGE: f32 = 64.0;

impl Splitter {
    /// The size after a key, kept in the range.
    pub fn key(self, key: SplitKey) -> f32 {
        let size = match key {
            SplitKey::Grow => self.size + SPLIT_STEP,
            SplitKey::Shrink => self.size - SPLIT_STEP,
            SplitKey::GrowMore => self.size + SPLIT_STEP_LARGE,
            SplitKey::ShrinkMore => self.size - SPLIT_STEP_LARGE,
            SplitKey::Min => self.min,
            SplitKey::Max => self.max,
        };
        size.clamp(self.min, self.max.max(self.min))
    }

    /// The value a screen reader reads: the size as a share of the range.
    pub fn percent(self) -> f32 {
        let span = (self.max - self.min).max(1.0);
        ((self.size - self.min) / span * 100.0).clamp(0.0, 100.0)
    }
}

/// The items of a virtualised axis to draw: those in the viewport plus
/// `overscan` on each side, never more than `cap`. Cost is proportional to
/// what is visible, whatever `count` is.
pub fn visible(
    offset: f32,
    viewport: f32,
    item: f32,
    count: usize,
    overscan: usize,
) -> Range<usize> {
    if count == 0 || item <= 0.0 || viewport <= 0.0 {
        return 0..0;
    }
    let first = (offset.max(0.0) / item).floor() as usize;
    let shown = (viewport / item).ceil() as usize + 1;
    let start = first.saturating_sub(overscan).min(count);
    let end = (first + shown + overscan)
        .min(count)
        .min(start + MAX_VISIBLE);
    start..end
}

/// The most rows or columns drawn in one frame, whatever the viewport: a
/// bound on a frame's work.
pub const MAX_VISIBLE: usize = 512;

/// A virtualised grid's cells to draw in one frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GridWindow {
    pub rows: Range<usize>,
    pub columns: Range<usize>,
}

impl GridWindow {
    /// The cells of a grid of `rows` × column widths at a scroll offset.
    pub fn new(
        offset: (f32, f32),
        viewport: (f32, f32),
        row_height: f32,
        rows: usize,
        widths: &[f32],
    ) -> Self {
        let rows = visible(offset.1, viewport.1, row_height, rows, 2);
        // Columns have their own widths: walk the prefix sums.
        let mut start = widths.len();
        let mut end = widths.len();
        let mut x = 0.0;
        for (i, w) in widths.iter().enumerate() {
            if start == widths.len() && x + w > offset.0 {
                start = i;
            }
            if x >= offset.0 + viewport.0 {
                end = i;
                break;
            }
            x += w;
        }
        let end = end.max(start).min(start + MAX_VISIBLE);
        Self {
            rows,
            columns: start..end,
        }
    }

    pub fn cells(&self) -> usize {
        self.rows.len() * self.columns.len()
    }
}

/// Progress of an operation.
#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    pub title: String,
    /// 0 to 1 when known.
    pub fraction: Option<f32>,
    /// A command that cancels it, if it can be cancelled.
    pub cancel: Option<Action>,
}

impl Progress {
    /// What a screen reader reads.
    pub fn announcement(&self) -> String {
        match self.fraction {
            Some(f) => format!("{}: {:.0}%", self.title, f.clamp(0.0, 1.0) * 100.0),
            None => format!("{}: in progress", self.title),
        }
    }
}

/// A count on an activity-bar button or a tab: "99+" past 99, nothing
/// at zero.
pub fn badge(count: usize) -> Option<String> {
    match count {
        0 => None,
        1..=99 => Some(count.to_string()),
        _ => Some("99+".into()),
    }
}

/// A key binding as a settings control shows and stores it, from a key
/// press: modifiers in a fixed order, then the key. `None` for a press
/// that cannot be a binding on its own (a bare modifier, or Escape, which
/// cancels the capture).
pub fn binding(ctrl: bool, alt: bool, shift: bool, command: bool, key: &str) -> Option<String> {
    if key.is_empty() || key == "Escape" {
        return None;
    }
    let mut parts = Vec::new();
    if ctrl {
        parts.push("Ctrl");
    }
    if alt {
        parts.push("Alt");
    }
    if shift {
        parts.push("Shift");
    }
    if command {
        parts.push("Cmd");
    }
    parts.push(key);
    Some(parts.join("+"))
}

/// The widths the left and right tool windows are drawn at in a window
/// whose room between the activity bars is `available`, so the editor
/// keeps `editor_min` (U4 small windows). The right one gives way first,
/// then the left, down to `min`; one that still does not fit is not drawn
/// this frame (`None`). The stored sizes are not changed: a larger window
/// gets them back.
pub fn fit_sides(
    available: f32,
    left: Option<f32>,
    right: Option<f32>,
    min: f32,
    editor_min: f32,
) -> (Option<f32>, Option<f32>) {
    let room = (available - editor_min).max(0.0);
    let total = |l: Option<f32>, r: Option<f32>| l.unwrap_or(0.0) + r.unwrap_or(0.0);
    let (mut l, mut r) = (left, right);
    let shrink = |side: &mut Option<f32>, excess: f32| -> f32 {
        let Some(w) = side else { return excess };
        let take = excess.min((*w - min).max(0.0));
        *w -= take;
        excess - take
    };
    let excess = total(l, r) - room;
    if excess > 0.0 {
        let excess = shrink(&mut r, excess);
        shrink(&mut l, excess);
    }
    if total(l, r) > room {
        r = None;
        l = left.map(|w| w.min(room));
    }
    if l.is_some_and(|w| w < min) {
        l = None;
    }
    (l, r)
}

/// The height the bottom dock is drawn at when `available` is the height
/// between the tab strip and the status bar: the editor keeps
/// `editor_min`; below `min` the dock is not drawn this frame.
pub fn fit_dock(available: f32, height: f32, min: f32, editor_min: f32) -> Option<f32> {
    let h = height.min((available - editor_min).max(0.0));
    (h >= min).then_some(h)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fits(widths: &[(f32, u8)]) -> Vec<Fit> {
        widths
            .iter()
            .map(|&(width, priority)| Fit { width, priority })
            .collect()
    }

    #[test]
    fn everything_fits_without_an_overflow_menu() {
        let o = overflow(&fits(&[(20.0, 1), (20.0, 1)]), 44.0, 4.0, 20.0);
        assert_eq!(o.shown, vec![0, 1]);
        assert!(o.hidden.is_empty());
    }

    #[test]
    fn the_lowest_priority_items_move_into_the_overflow_menu_in_order() {
        // Run (9), Debug (9), Build (5), Test (5), Stop (7).
        let items = fits(&[(40.0, 9), (40.0, 9), (40.0, 5), (40.0, 5), (40.0, 7)]);
        let o = overflow(&items, 150.0, 4.0, 20.0);
        assert_eq!(o.shown, vec![0, 1], "126 points of room: two items");
        assert_eq!(o.hidden, vec![2, 3, 4]);
        let o = overflow(&items, 170.0, 4.0, 20.0);
        assert_eq!(o.shown, vec![0, 1, 4], "Stop outranks Build and Test");
        assert_eq!(o.hidden, vec![2, 3]);
        let o = overflow(&items, 10.0, 4.0, 20.0);
        assert!(o.shown.is_empty(), "nothing overlaps: all in the menu");
        assert_eq!(o.hidden.len(), 5);
    }

    #[test]
    fn a_splitter_moves_by_steps_and_stays_in_its_range() {
        let s = Splitter {
            size: 260.0,
            min: 120.0,
            max: 800.0,
        };
        assert_eq!(s.key(SplitKey::Grow), 276.0);
        assert_eq!(s.key(SplitKey::ShrinkMore), 196.0);
        assert_eq!(s.key(SplitKey::Min), 120.0);
        assert_eq!(s.key(SplitKey::Max), 800.0);
        let edge = Splitter { size: 124.0, ..s };
        assert_eq!(edge.key(SplitKey::ShrinkMore), 120.0);
        assert_eq!(Splitter { size: 120.0, ..s }.percent(), 0.0);
        assert_eq!(Splitter { size: 800.0, ..s }.percent(), 100.0);
    }

    #[test]
    fn virtualisation_costs_what_is_visible_at_a_million_rows() {
        let rows = visible(0.0, 600.0, 22.0, 1_000_000, 2);
        assert_eq!(rows, 0..31);
        let far = visible(22.0 * 900_000.0, 600.0, 22.0, 1_000_000, 2);
        assert_eq!(far.start, 899_998);
        assert_eq!(far.len(), 33);
        let end = visible(22.0 * 1_000_000.0, 600.0, 22.0, 1_000_000, 2);
        assert!(end.end == 1_000_000 && end.len() <= 3);
        assert_eq!(visible(0.0, 600.0, 22.0, 0, 2), 0..0);
        // A huge viewport is still bounded.
        assert_eq!(visible(0.0, 1e9, 1.0, 1_000_000, 0).len(), MAX_VISIBLE);
    }

    #[test]
    fn a_grid_draws_only_the_cells_in_view() {
        let widths = vec![100.0; 1_000];
        let w = GridWindow::new((0.0, 0.0), (800.0, 600.0), 22.0, 1_000_000, &widths);
        assert_eq!(w.columns, 0..8);
        assert_eq!(w.rows, 0..31);
        assert_eq!(w.cells(), 248);
        let w = GridWindow::new(
            (50_050.0, 22.0 * 500_000.0),
            (800.0, 600.0),
            22.0,
            1_000_000,
            &widths,
        );
        assert_eq!(w.columns, 500..509);
        assert_eq!(w.rows.start, 499_998);
        let none = GridWindow::new((0.0, 0.0), (800.0, 600.0), 22.0, 10, &[]);
        assert_eq!(none.cells(), 0);
    }

    #[test]
    fn states_announce_their_kind_and_offer_a_command() {
        let s = ViewState::Unavailable {
            reason: "Open a folder to search it.".into(),
            action: Some(Action::new("workspace.openFolder", "Open Folder…")),
        };
        assert_eq!(s.announcement(), "Unavailable: Open a folder to search it.");
        assert_eq!(s.action().unwrap().command, "workspace.openFolder");
        let l = ViewState::Loading {
            what: "history".into(),
        };
        assert_eq!(l.message(), "Loading history…");
        assert!(l.action().is_none());
    }

    #[test]
    fn badges_and_bindings_have_one_spelling() {
        assert_eq!(badge(0), None);
        assert_eq!(badge(7).as_deref(), Some("7"));
        assert_eq!(badge(150).as_deref(), Some("99+"));
        assert_eq!(
            binding(true, false, true, false, "F5").as_deref(),
            Some("Ctrl+Shift+F5")
        );
        assert_eq!(binding(false, false, false, false, "Escape"), None);
        let p = Progress {
            title: "Indexing".into(),
            fraction: Some(0.42),
            cancel: None,
        };
        assert_eq!(p.announcement(), "Indexing: 42%");
    }

    #[test]
    fn tool_windows_give_way_right_first_and_the_editor_keeps_its_room() {
        let fit = |a, l, r| fit_sides(a, l, r, 120.0, 320.0);
        assert_eq!(
            fit(2000.0, Some(260.0), Some(305.0)),
            (Some(260.0), Some(305.0))
        );
        // 850 - 320 = 530 room: the right one gives 35.
        assert_eq!(
            fit(850.0, Some(260.0), Some(305.0)),
            (Some(260.0), Some(270.0))
        );
        // 700: room 380; right down to 120, left 260.
        assert_eq!(
            fit(700.0, Some(260.0), Some(305.0)),
            (Some(260.0), Some(120.0))
        );
        // 600: room 280; right at 120, left at 160.
        assert_eq!(
            fit(600.0, Some(260.0), Some(305.0)),
            (Some(160.0), Some(120.0))
        );
        // 500: room 180; both at their minimum do not fit: right goes.
        assert_eq!(fit(500.0, Some(260.0), Some(305.0)), (Some(180.0), None));
        // 400: room 80: nothing fits beside the editor.
        assert_eq!(fit(400.0, Some(260.0), Some(305.0)), (None, None));
        assert_eq!(fit(400.0, None, None), (None, None));
        assert_eq!(fit(600.0, None, Some(305.0)), (None, Some(280.0)));
    }

    #[test]
    fn the_dock_gives_way_before_the_editor() {
        assert_eq!(fit_dock(800.0, 230.0, 60.0, 120.0), Some(230.0));
        assert_eq!(fit_dock(300.0, 230.0, 60.0, 120.0), Some(180.0));
        assert_eq!(fit_dock(150.0, 230.0, 60.0, 120.0), None);
    }
}
