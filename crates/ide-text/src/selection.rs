use std::ops::Range;

/// A single selection in char offsets. `head` is the caret; `anchor` is the
/// fixed end. An empty selection (`anchor == head`) is a plain caret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
}

impl Selection {
    pub const fn caret(offset: usize) -> Self {
        Self {
            anchor: offset,
            head: offset,
        }
    }

    pub const fn new(anchor: usize, head: usize) -> Self {
        Self { anchor, head }
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    pub fn start(&self) -> usize {
        self.anchor.min(self.head)
    }

    pub fn end(&self) -> usize {
        self.anchor.max(self.head)
    }

    /// The selected char range, ordered.
    pub fn range(&self) -> Range<usize> {
        self.start()..self.end()
    }

    /// Clamp both ends to a document of `len_chars` chars.
    pub fn clamped(self, len_chars: usize) -> Self {
        Self {
            anchor: self.anchor.min(len_chars),
            head: self.head.min(len_chars),
        }
    }
}

/// Most selection ranges a [`SelectionSet`] keeps (multi-cursor). More are
/// dropped from the end, never the primary.
pub const MAX_SELECTION_RANGES: usize = 1000;

/// Several selections edited together (multi-cursor). `primary` is the one
/// the caret, scrolling and single-cursor commands follow; `secondary` holds
/// the others in any order. A plain selection is a set with no secondaries.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SelectionSet {
    pub primary: Selection,
    pub secondary: Vec<Selection>,
}

impl SelectionSet {
    pub fn new(primary: Selection, mut secondary: Vec<Selection>) -> Self {
        secondary.truncate(MAX_SELECTION_RANGES - 1);
        Self { primary, secondary }
    }

    /// Clamp every range to a document of `len_chars` chars.
    pub fn clamped(self, len_chars: usize) -> Self {
        Self {
            primary: self.primary.clamped(len_chars),
            secondary: self
                .secondary
                .into_iter()
                .map(|s| s.clamped(len_chars))
                .collect(),
        }
    }

    /// The set with its secondaries in ascending order and no two ranges
    /// sharing text: overlapping ranges merge, and so do ranges that touch
    /// when one of them is a caret (two carets at one place become one). A
    /// merged range keeps the direction of the primary when it is part of
    /// it, else of its first range, and the primary stays the primary.
    pub fn normalized(self) -> Self {
        if self.secondary.is_empty() {
            return self;
        }
        let mut all: Vec<(Selection, bool)> = std::iter::once((self.primary, true))
            .chain(self.secondary.into_iter().map(|s| (s, false)))
            .collect();
        all.sort_by_key(|(s, primary)| (s.start(), s.end(), !*primary));
        let mut merged: Vec<(Selection, bool)> = Vec::with_capacity(all.len());
        for (sel, primary) in all {
            if let Some((last, last_primary)) = merged.last_mut() {
                let shares = sel.start() < last.end()
                    || (sel.start() == last.end() && (sel.is_empty() || last.is_empty()));
                if shares {
                    let (start, end) = (last.start(), last.end().max(sel.end()));
                    let backward = if primary && !*last_primary {
                        sel.head < sel.anchor
                    } else {
                        last.head < last.anchor
                    };
                    *last = if backward {
                        Selection::new(end, start)
                    } else {
                        Selection::new(start, end)
                    };
                    *last_primary |= primary;
                    continue;
                }
            }
            merged.push((sel, primary));
        }
        let at = merged.iter().position(|(_, p)| *p).unwrap_or(0);
        let primary = merged.remove(at).0;
        Self::new(primary, merged.into_iter().map(|(s, _)| s).collect())
    }

    /// Every range, primary included, in ascending order (after
    /// [`normalized`](Self::normalized)), with the primary's index.
    pub fn ordered(&self) -> (Vec<Selection>, usize) {
        let mut all: Vec<Selection> = Vec::with_capacity(self.secondary.len() + 1);
        all.push(self.primary);
        all.extend(self.secondary.iter().copied());
        all.sort_by_key(|s| (s.start(), s.end()));
        let index = all.iter().position(|s| *s == self.primary).unwrap_or(0);
        (all, index)
    }
}

impl From<Selection> for SelectionSet {
    fn from(primary: Selection) -> Self {
        Self {
            primary,
            secondary: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_set_clamps_and_bounds_ranges() {
        let set = SelectionSet::new(Selection::caret(9), vec![Selection::new(2, 12); 5000]);
        assert_eq!(set.secondary.len(), MAX_SELECTION_RANGES - 1);
        let set = set.clamped(4);
        assert_eq!(set.primary, Selection::caret(4));
        assert!(set.secondary.iter().all(|s| *s == Selection::new(2, 4)));
    }

    #[test]
    fn range_is_ordered() {
        let s = Selection::new(5, 2);
        assert_eq!(s.range(), 2..5);
        assert!(!s.is_empty());
        assert!(Selection::caret(3).is_empty());
        assert_eq!(Selection::new(9, 1).clamped(4), Selection::new(4, 1));
    }

    #[test]
    fn normalizing_sorts_and_merges_ranges_that_share_text() {
        let set = SelectionSet::new(
            Selection::caret(5),
            vec![
                Selection::new(9, 7),
                Selection::caret(1),
                Selection::new(2, 4),
                Selection::caret(4),
                Selection::caret(5),
                Selection::new(10, 12),
            ],
        )
        .normalized();
        assert_eq!(
            set.primary,
            Selection::caret(5),
            "duplicate caret folded in"
        );
        assert_eq!(
            set.secondary,
            vec![
                Selection::caret(1),
                Selection::new(2, 4),
                Selection::new(9, 7),
                Selection::new(10, 12),
            ],
            "a caret touching a range joins it; touching ranges stay apart"
        );
        let set = SelectionSet::new(Selection::new(6, 3), vec![Selection::new(1, 4)]).normalized();
        assert_eq!(
            set,
            SelectionSet::from(Selection::new(6, 1)),
            "primary's direction"
        );
        let (all, primary) =
            SelectionSet::new(Selection::caret(5), vec![Selection::caret(1)]).ordered();
        assert_eq!(
            (all, primary),
            (vec![Selection::caret(1), Selection::caret(5)], 1)
        );
    }
}
