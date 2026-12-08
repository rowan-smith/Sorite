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
}
