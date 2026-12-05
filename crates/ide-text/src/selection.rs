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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_is_ordered() {
        let s = Selection::new(5, 2);
        assert_eq!(s.range(), 2..5);
        assert!(!s.is_empty());
        assert!(Selection::caret(3).is_empty());
        assert_eq!(Selection::new(9, 1).clamped(4), Selection::new(4, 1));
    }
}
