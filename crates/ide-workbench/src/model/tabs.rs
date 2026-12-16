//! Editor groups and their tabs: pinned tabs first, drag-and-drop
//! reordering within and between groups, splits, and the recently closed
//! list. A port of the WebView workbench's `tabsModel.ts` extended to
//! several groups. The documents stay in the core: a tab is a key (a
//! document id in the app, anything comparable in tests), and a reopened
//! tab is the file opened again, never a stale copy.

/// At most this many closed editors can be reopened.
pub const MAX_CLOSED: usize = 20;
/// At most this many editor groups (splits).
pub const MAX_GROUPS: usize = 8;

/// Pinned tabs first, each part in its own order.
pub fn order_tabs<K: Clone + PartialEq>(tabs: &[K], pinned: &[K]) -> Vec<K> {
    let mut out: Vec<K> = tabs
        .iter()
        .filter(|t| pinned.contains(t))
        .cloned()
        .collect();
    out.extend(tabs.iter().filter(|t| !pinned.contains(t)).cloned());
    out
}

/// Move `doc` to where `target` is (before it when moving left, after it
/// when moving right). A tab never crosses the pinned boundary.
pub fn move_tab<K: Clone + PartialEq>(tabs: &[K], pinned: &[K], doc: &K, target: &K) -> Vec<K> {
    let mut ordered = order_tabs(tabs, pinned);
    let from = ordered.iter().position(|t| t == doc);
    let to = ordered.iter().position(|t| t == target);
    let (Some(from), Some(to)) = (from, to) else {
        return ordered;
    };
    if from == to || pinned.contains(doc) != pinned.contains(target) {
        return ordered;
    }
    let moved = ordered.remove(from);
    ordered.insert(to, moved);
    ordered
}

/// Remember a closed file (most recent last, no duplicates, bounded).
pub fn remember_closed<P: Clone + PartialEq>(closed: &mut Vec<P>, path: P) {
    closed.retain(|p| *p != path);
    closed.push(path);
    if closed.len() > MAX_CLOSED {
        let extra = closed.len() - MAX_CLOSED;
        closed.drain(..extra);
    }
}

/// The file to reopen, skipping files open now (those are dropped from
/// the list).
pub fn take_closed<P: PartialEq>(closed: &mut Vec<P>, open: &dyn Fn(&P) -> bool) -> Option<P> {
    while let Some(path) = closed.pop() {
        if !open(&path) {
            return Some(path);
        }
    }
    None
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group<K> {
    /// In display order: pinned ones first.
    pub tabs: Vec<K>,
    pub pinned: Vec<K>,
    pub active: Option<K>,
}

impl<K> Default for Group<K> {
    fn default() -> Self {
        Self {
            tabs: Vec::new(),
            pinned: Vec::new(),
            active: None,
        }
    }
}

impl<K: Clone + PartialEq> Group<K> {
    fn insert(&mut self, doc: K, at: Option<usize>, pinned: bool) {
        if self.tabs.contains(&doc) {
            return;
        }
        let boundary = self.pinned.len();
        let index = if pinned {
            at.unwrap_or(boundary).min(boundary)
        } else {
            at.unwrap_or(self.tabs.len())
                .clamp(boundary, self.tabs.len())
        };
        if pinned {
            self.pinned.push(doc.clone());
        }
        self.tabs.insert(index, doc);
    }

    /// Put the unpinned tabs listed in `order` into that order, within
    /// the places they already hold; every other tab stays where it is.
    /// A session's tabs open as their reads finish, in any order; this
    /// gives them back the order they had.
    pub fn arrange(&mut self, order: &[K]) {
        let listed: Vec<K> = order
            .iter()
            .filter(|k| self.tabs.contains(k) && !self.pinned.contains(k))
            .cloned()
            .collect();
        let mut next = listed.into_iter();
        for i in 0..self.tabs.len() {
            if order.contains(&self.tabs[i])
                && !self.pinned.contains(&self.tabs[i])
                && let Some(k) = next.next()
            {
                self.tabs[i] = k;
            }
        }
    }

    fn remove(&mut self, doc: &K) -> bool {
        let Some(i) = self.tabs.iter().position(|t| t == doc) else {
            return false;
        };
        self.tabs.remove(i);
        self.pinned.retain(|p| p != doc);
        if self.active.as_ref() == Some(doc) {
            // The neighbour to the right, else to the left.
            self.active = self.tabs.get(i).or(self.tabs.last()).cloned();
        }
        true
    }
}

/// Editor groups side by side; one is active.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Groups<K> {
    pub groups: Vec<Group<K>>,
    pub active: usize,
}

impl<K> Default for Groups<K> {
    fn default() -> Self {
        Self {
            groups: vec![Group::default()],
            active: 0,
        }
    }
}

impl<K: Clone + PartialEq> Groups<K> {
    pub fn active_group(&self) -> &Group<K> {
        &self.groups[self.active]
    }

    /// The active tab of the active group.
    pub fn active_doc(&self) -> Option<&K> {
        self.active_group().active.as_ref()
    }

    /// Open `doc` in the active group (or show it there if it is open).
    pub fn open(&mut self, doc: K) {
        let g = &mut self.groups[self.active];
        g.insert(doc.clone(), None, false);
        g.active = Some(doc);
    }

    /// Add `doc` to the active group without showing it (it opens behind
    /// the active tab).
    pub fn add_behind(&mut self, doc: K) {
        let g = &mut self.groups[self.active];
        g.insert(doc.clone(), None, false);
        if g.active.is_none() {
            g.active = Some(doc);
        }
    }

    /// Focus a group by index.
    pub fn focus_group(&mut self, group: usize) {
        if group < self.groups.len() {
            self.active = group;
        }
    }

    /// Close `doc` in `group`. An emptied group goes away unless it is the
    /// last. Returns whether the document is still open in another group
    /// (the host closes it in the core only when not).
    pub fn close(&mut self, group: usize, doc: &K) -> bool {
        let Some(g) = self.groups.get_mut(group) else {
            return self.is_open(doc);
        };
        g.remove(doc);
        if g.tabs.is_empty() && self.groups.len() > 1 {
            self.groups.remove(group);
            if self.active >= group && self.active > 0 {
                self.active -= 1;
            }
        }
        self.is_open(doc)
    }

    /// The document was closed in the core: drop every tab of it.
    pub fn forget(&mut self, doc: &K) {
        for i in (0..self.groups.len()).rev() {
            if self.groups[i].tabs.contains(doc) {
                self.close(i, doc);
            }
        }
    }

    pub fn is_open(&self, doc: &K) -> bool {
        self.groups.iter().any(|g| g.tabs.contains(doc))
    }

    /// Show `new` in place of `old` wherever `old` is open: same place,
    /// pinned state and active state (a tab whose content was swapped,
    /// such as a comparison switched to another one).
    pub fn replace(&mut self, old: &K, new: K) {
        for g in &mut self.groups {
            for t in g.tabs.iter_mut().chain(g.pinned.iter_mut()) {
                if t == old {
                    *t = new.clone();
                }
            }
            if g.active.as_ref() == Some(old) {
                g.active = Some(new.clone());
            }
        }
    }

    pub fn pin(&mut self, group: usize, doc: &K, pinned: bool) {
        let Some(g) = self.groups.get_mut(group) else {
            return;
        };
        if !g.tabs.contains(doc) || g.pinned.contains(doc) == pinned {
            return;
        }
        if pinned {
            g.pinned.push(doc.clone());
        } else {
            g.pinned.retain(|p| p != doc);
        }
        g.tabs = order_tabs(&g.tabs, &g.pinned);
    }

    /// Drag `doc` onto `target` within one group.
    pub fn reorder(&mut self, group: usize, doc: &K, target: &K) {
        if let Some(g) = self.groups.get_mut(group) {
            g.tabs = move_tab(&g.tabs, &g.pinned, doc, target);
        }
    }

    /// Drag `doc` from one group to another at `index` (it lands in its
    /// part: a pinned tab among the pinned ones). Moving the only tab
    /// closes its group.
    pub fn move_to_group(&mut self, from: usize, doc: &K, to: usize, index: Option<usize>) {
        if from == to || to >= self.groups.len() || from >= self.groups.len() {
            return;
        }
        if !self.groups[from].tabs.contains(doc) {
            return;
        }
        let pinned = self.groups[from].pinned.contains(doc);
        let target = &mut self.groups[to];
        if target.tabs.contains(doc) {
            target.active = Some(doc.clone());
        } else {
            target.insert(doc.clone(), index, pinned);
            target.active = Some(doc.clone());
        }
        self.active = to;
        self.close(from, doc);
    }

    /// Split: open `doc` in a new group to the right of the active one.
    /// Refused past [`MAX_GROUPS`].
    pub fn split(&mut self, doc: K) -> bool {
        if self.groups.len() >= MAX_GROUPS {
            return false;
        }
        let mut g = Group::default();
        g.insert(doc.clone(), None, false);
        g.active = Some(doc);
        self.groups.insert(self.active + 1, g);
        self.active += 1;
        true
    }

    /// Next (1) or previous (-1) tab of the active group, wrapping.
    pub fn cycle(&mut self, delta: isize) {
        let g = &mut self.groups[self.active];
        if g.tabs.is_empty() {
            return;
        }
        let n = g.tabs.len() as isize;
        let i = g
            .active
            .as_ref()
            .and_then(|a| g.tabs.iter().position(|t| t == a))
            .unwrap_or(0) as isize;
        g.active = Some(g.tabs[(i + delta).rem_euclid(n) as usize].clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrange_restores_an_order_within_the_places_tabs_hold() {
        let mut g = Group::default();
        for k in [9, 3, 1, 8, 2] {
            g.insert(k, None, false);
        }
        g.insert(7, None, true);
        g.pinned.push(1);
        // 9 and 8 are not part of the order; 1 is pinned and stays put.
        g.arrange(&[1, 2, 3, 4]);
        assert_eq!(g.tabs, vec![7, 9, 2, 1, 8, 3]);
        g.arrange(&[]);
        assert_eq!(g.tabs, vec![7, 9, 2, 1, 8, 3]);
    }

    fn v(s: &[&'static str]) -> Vec<&'static str> {
        s.to_vec()
    }

    #[test]
    fn puts_pinned_tabs_first_and_keeps_their_order() {
        assert_eq!(
            order_tabs(&v(&["a", "b", "c", "d"]), &v(&["c", "a"])),
            ["a", "c", "b", "d"]
        );
    }

    #[test]
    fn drags_within_a_group_but_never_across_the_pinned_boundary() {
        let pinned = v(&["a"]);
        let tabs = v(&["a", "b", "c", "d"]);
        assert_eq!(move_tab(&tabs, &pinned, &"d", &"b"), ["a", "d", "b", "c"]);
        assert_eq!(move_tab(&tabs, &pinned, &"b", &"d"), ["a", "c", "d", "b"]);
        assert_eq!(
            move_tab(&v(&["a", "b", "c"]), &pinned, &"c", &"a"),
            ["a", "b", "c"]
        );
    }

    #[test]
    fn reopens_the_most_recently_closed_file_that_is_not_open_bounded() {
        let mut closed = Vec::new();
        for i in 0..MAX_CLOSED + 5 {
            remember_closed(&mut closed, format!("f{i}"));
        }
        assert_eq!(closed.len(), MAX_CLOSED);
        remember_closed(&mut closed, "f10".to_string());
        assert_eq!(take_closed(&mut closed, &|_| false).as_deref(), Some("f10"));
        let open = format!("f{}", MAX_CLOSED + 4);
        let next = take_closed(&mut closed, &|p| *p == open);
        assert_eq!(next, Some(format!("f{}", MAX_CLOSED + 3)));
        assert_eq!(take_closed(&mut Vec::<String>::new(), &|_| false), None);
    }

    #[test]
    fn groups_split_move_and_close() {
        let mut g = Groups::default();
        g.open("a");
        g.open("b");
        g.open("c");
        g.pin(0, &"c", true);
        assert_eq!(g.groups[0].tabs, ["c", "a", "b"]);
        assert_eq!(g.active_doc(), Some(&"c"));
        // Split shows the same document in a second group.
        assert!(g.split("a"));
        assert_eq!(g.active, 1);
        assert!(g.close(1, &"a"), "still open in the first group");
        assert_eq!(g.groups.len(), 1, "an emptied group goes away");
        // Drag a pinned tab to another group: it lands among the pinned.
        g.split("b");
        g.pin(1, &"b", true);
        g.open("d");
        g.move_to_group(0, &"c", 1, Some(5));
        assert_eq!(g.groups[1].tabs, ["b", "c", "d"]);
        assert_eq!(g.groups[1].pinned, ["b", "c"]);
        assert_eq!(g.active, 1);
        assert_eq!(g.active_doc(), Some(&"c"));
        // Moving the last tab out closes its group.
        g.move_to_group(0, &"a", 1, None);
        g.move_to_group(0, &"b", 1, None);
        assert_eq!(g.groups.len(), 1);
        assert_eq!(g.groups[0].tabs, ["b", "c", "d", "a"]);
        // Closed in the core: every tab of it goes.
        g.split("d");
        g.forget(&"d");
        assert!(!g.is_open(&"d"));
        assert_eq!(g.groups.len(), 1);
    }

    #[test]
    fn cycling_wraps_and_closing_activates_a_neighbour() {
        let mut g = Groups::default();
        for d in ["a", "b", "c"] {
            g.open(d);
        }
        g.cycle(1);
        assert_eq!(g.active_doc(), Some(&"a"));
        g.cycle(-1);
        assert_eq!(g.active_doc(), Some(&"c"));
        g.cycle(-1);
        g.close(0, &"b");
        assert_eq!(g.active_doc(), Some(&"c"));
        g.reorder(0, &"c", &"a");
        assert_eq!(g.groups[0].tabs, ["c", "a"]);
    }

    #[test]
    fn splits_are_bounded() {
        let mut g = Groups::default();
        g.open(0);
        for i in 1..MAX_GROUPS {
            assert!(g.split(i));
        }
        assert!(!g.split(99));
        assert_eq!(g.groups.len(), MAX_GROUPS);
    }

    #[test]
    fn a_replaced_tab_keeps_its_place_pin_and_focus() {
        let mut g: Groups<u32> = Groups::default();
        g.open(1);
        g.open(2);
        g.open(3);
        g.pin(0, &2, true);
        g.open(2);
        g.replace(&2, 9);
        assert_eq!(g.groups[0].tabs, [9, 1, 3]);
        assert_eq!(g.groups[0].pinned, [9]);
        assert_eq!(g.active_doc(), Some(&9));
        assert!(!g.is_open(&2));
    }
}
