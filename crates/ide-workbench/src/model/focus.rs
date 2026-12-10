//! Keyboard focus between the workbench's regions, with a bounded history
//! and modal traps. F6 walks the visible regions; a region that is hidden
//! while focused hands focus back to the editors; while a menu, the palette
//! or a dialog is open, focus stays inside it and returns where it was when
//! it closes.

use std::collections::VecDeque;

use ide_core::config::WorkbenchLayout;

use super::views::{Dock, dock_visible};

/// Regions remembered for "focus back".
pub const MAX_HISTORY: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Region {
    /// The left, right or bottom dock.
    Dock(Dock),
    /// Editor group `n`.
    Editors(usize),
    StatusBar,
}

/// Something that traps focus while open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modal {
    Menu,
    Palette,
    Dialog,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Focus {
    current: Region,
    history: VecDeque<Region>,
    /// One modal at a time (dialogs are queued by their owner).
    modal: Option<(Modal, Region)>,
}

impl Default for Focus {
    fn default() -> Self {
        Self {
            current: Region::Editors(0),
            history: VecDeque::new(),
            modal: None,
        }
    }
}

/// The regions F6 walks, in order, that are on screen.
pub fn cycle_order(layout: &WorkbenchLayout, groups: usize) -> Vec<Region> {
    let mut regions = Vec::new();
    if dock_visible(layout, Dock::Left) {
        regions.push(Region::Dock(Dock::Left));
    }
    regions.extend((0..groups.max(1)).map(Region::Editors));
    if dock_visible(layout, Dock::Right) {
        regions.push(Region::Dock(Dock::Right));
    }
    if dock_visible(layout, Dock::Bottom) {
        regions.push(Region::Dock(Dock::Bottom));
    }
    regions.push(Region::StatusBar);
    regions
}

impl Focus {
    pub fn current(&self) -> Region {
        self.current
    }

    pub fn modal(&self) -> Option<Modal> {
        self.modal.map(|(m, _)| m)
    }

    /// Move focus to `region` (a click, a command). Ignored while a modal
    /// is open.
    pub fn focus(&mut self, region: Region) -> bool {
        if self.modal.is_some() || region == self.current {
            return false;
        }
        self.history.push_back(self.current);
        if self.history.len() > MAX_HISTORY {
            self.history.pop_front();
        }
        self.current = region;
        true
    }

    /// F6 (1) or Shift+F6 (-1): the next visible region. Trapped while a
    /// modal is open.
    pub fn cycle(&mut self, delta: isize, layout: &WorkbenchLayout, groups: usize) {
        if self.modal.is_some() {
            return;
        }
        let order = cycle_order(layout, groups);
        let n = order.len() as isize;
        let i = order.iter().position(|r| *r == self.current);
        let next = match i {
            Some(i) => order[(i as isize + delta).rem_euclid(n) as usize],
            None => Region::Editors(0),
        };
        self.focus(next);
    }

    /// The region focused before this one that is still visible.
    pub fn back(&mut self, layout: &WorkbenchLayout, groups: usize) {
        if self.modal.is_some() {
            return;
        }
        let order = cycle_order(layout, groups);
        while let Some(r) = self.history.pop_back() {
            if order.contains(&r) && r != self.current {
                self.current = r;
                return;
            }
        }
    }

    /// The layout or the groups changed: a focused region that went away
    /// gives focus to the editors.
    pub fn reconcile(&mut self, layout: &WorkbenchLayout, groups: usize) {
        let order = cycle_order(layout, groups);
        let fix = |r: Region| {
            if order.contains(&r) {
                r
            } else if let Region::Editors(g) = r {
                Region::Editors(g.min(groups.max(1) - 1))
            } else {
                Region::Editors(0)
            }
        };
        match &mut self.modal {
            Some((_, saved)) => *saved = fix(*saved),
            None => self.current = fix(self.current),
        }
    }

    /// Open a modal; false when one is open already (one at a time).
    pub fn open_modal(&mut self, modal: Modal) -> bool {
        if self.modal.is_some() {
            return false;
        }
        self.modal = Some((modal, self.current));
        true
    }

    /// Close the modal; focus returns to the region that opened it.
    pub fn close_modal(&mut self) -> Option<Region> {
        let (_, saved) = self.modal.take()?;
        self.current = saved;
        Some(saved)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f6_walks_visible_regions_only() {
        let mut layout = WorkbenchLayout::default();
        let mut f = Focus::default();
        f.cycle(1, &layout, 2);
        assert_eq!(f.current(), Region::Editors(1));
        f.cycle(1, &layout, 2);
        assert_eq!(f.current(), Region::StatusBar);
        f.cycle(1, &layout, 2);
        assert_eq!(f.current(), Region::Dock(Dock::Left));
        layout.panel_visible = true;
        f.cycle(-1, &layout, 2);
        assert_eq!(f.current(), Region::StatusBar);
        f.cycle(-1, &layout, 2);
        assert_eq!(f.current(), Region::Dock(Dock::Bottom));
        layout.zen = true;
        f.reconcile(&layout, 2);
        assert_eq!(f.current(), Region::Editors(0), "hidden region hands back");
        f.cycle(1, &layout, 1);
        assert_eq!(f.current(), Region::StatusBar);
    }

    #[test]
    fn a_modal_traps_focus_and_returns_it() {
        let layout = WorkbenchLayout::default();
        let mut f = Focus::default();
        f.focus(Region::Dock(Dock::Left));
        assert!(f.open_modal(Modal::Menu));
        assert!(!f.open_modal(Modal::Dialog), "one at a time");
        f.cycle(1, &layout, 1);
        assert!(!f.focus(Region::StatusBar));
        assert_eq!(f.current(), Region::Dock(Dock::Left));
        assert_eq!(f.close_modal(), Some(Region::Dock(Dock::Left)));
        assert_eq!(f.modal(), None);
        assert_eq!(f.close_modal(), None);
    }

    #[test]
    fn history_is_bounded_and_skips_regions_that_went_away() {
        let layout = WorkbenchLayout {
            panel_visible: true,
            ..WorkbenchLayout::default()
        };
        let mut f = Focus::default();
        f.focus(Region::Dock(Dock::Bottom));
        f.focus(Region::Editors(1));
        f.focus(Region::StatusBar);
        f.back(&layout, 1);
        assert_eq!(f.current(), Region::Dock(Dock::Bottom), "group 1 is gone");
        for i in 0..100 {
            f.focus(Region::Editors(i % 2));
        }
        assert_eq!(f.history.len(), MAX_HISTORY);
        // A closed group moves focus to the last remaining one.
        f.focus(Region::Editors(3));
        f.reconcile(&layout, 2);
        assert_eq!(f.current(), Region::Editors(1));
    }
}
