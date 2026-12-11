//! Frame replacement inside a tool window (ADR 0074 navigation, a shared
//! workbench component): a page replaces the tool window's content, a
//! breadcrumb in the frame header names the way back, and choosing a
//! crumb returns to that page. The tool window keeps its size and the
//! workbench layout does not change; no window or modal opens.
//!
//! The stack only says which page is shown and what the header reads.
//! What a page must restore when it is shown again (a list's query,
//! selection and scroll) stays with the page's own state, which is not
//! dropped while a deeper page is shown.

/// Pages a frame may stack, at most (a bound, not a design depth).
pub const MAX_DEPTH: usize = 8;

/// One page above the root, with the crumbs it adds to the header
/// (`Extensions > Rainbow Brackets > Settings` adds two).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Frame<P> {
    page: P,
    crumbs: Vec<String>,
}

/// A crumb of the header: its text and the depth choosing it returns to
/// (0 is the root page).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crumb {
    pub text: String,
    pub depth: usize,
    /// The page shown now (not a link).
    pub current: bool,
}

/// The pages shown in one tool window, the root first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameStack<P> {
    root: String,
    frames: Vec<Frame<P>>,
}

impl<P> FrameStack<P> {
    /// A stack showing the root page, titled `root` in the header.
    pub fn new(root: impl Into<String>) -> Self {
        Self {
            root: root.into(),
            frames: Vec::new(),
        }
    }

    /// Show `page` over the current one. Beyond [`MAX_DEPTH`] the
    /// deepest page is replaced.
    pub fn push(&mut self, page: P, crumbs: Vec<String>) {
        if self.frames.len() >= MAX_DEPTH {
            self.frames.pop();
        }
        self.frames.push(Frame { page, crumbs });
    }

    /// The page shown, `None` for the root.
    pub fn current(&self) -> Option<&P> {
        self.frames.last().map(|f| &f.page)
    }

    pub fn current_mut(&mut self) -> Option<&mut P> {
        self.frames.last_mut().map(|f| &mut f.page)
    }

    pub fn depth(&self) -> usize {
        self.frames.len()
    }

    /// Return to `depth` (0: the root). Deeper pages are dropped.
    pub fn back_to(&mut self, depth: usize) {
        self.frames.truncate(depth);
    }

    /// Back one page; false at the root.
    pub fn back(&mut self) -> bool {
        self.frames.pop().is_some()
    }

    /// Drop every page `keep` refuses (one that no longer exists), and the
    /// pages above it.
    pub fn retain(&mut self, mut keep: impl FnMut(&P) -> bool) {
        if let Some(gone) = self.frames.iter().position(|f| !keep(&f.page)) {
            self.frames.truncate(gone);
        }
    }

    /// The header's crumbs: the root, then each page's. Only shown when a
    /// page is over the root.
    pub fn breadcrumb(&self) -> Vec<Crumb> {
        let mut out = vec![Crumb {
            text: self.root.clone(),
            depth: 0,
            current: self.frames.is_empty(),
        }];
        let last = self.frames.len();
        for (i, frame) in self.frames.iter().enumerate() {
            let n = frame.crumbs.len();
            for (j, text) in frame.crumbs.iter().enumerate() {
                out.push(Crumb {
                    text: text.clone(),
                    depth: i + 1,
                    current: i + 1 == last && j + 1 == n,
                });
            }
        }
        out
    }

    /// The header's text for a screen reader: the crumbs joined.
    pub fn label(&self) -> String {
        self.breadcrumb()
            .iter()
            .map(|c| c.text.as_str())
            .collect::<Vec<_>>()
            .join(" > ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_stack_and_crumbs_return_to_their_depth() {
        let mut s: FrameStack<&str> = FrameStack::new("Extensions");
        assert_eq!(s.current(), None);
        assert_eq!(s.breadcrumb().len(), 1);
        s.push(
            "settings:rainbow",
            vec!["Rainbow Brackets".into(), "Settings".into()],
        );
        assert_eq!(s.label(), "Extensions > Rainbow Brackets > Settings");
        let crumbs = s.breadcrumb();
        assert_eq!(crumbs[1].depth, 1);
        assert!(!crumbs[1].current && crumbs[2].current && !crumbs[0].current);
        s.push("colour", vec!["Colours".into()]);
        assert_eq!(s.depth(), 2);
        s.back_to(crumbs[1].depth);
        assert_eq!(s.current(), Some(&"settings:rainbow"));
        s.back_to(0);
        assert_eq!(s.current(), None);
        assert!(!s.back());
    }

    #[test]
    fn the_depth_is_bounded_and_gone_pages_are_dropped() {
        let mut s: FrameStack<usize> = FrameStack::new("Root");
        for i in 0..20 {
            s.push(i, vec![i.to_string()]);
        }
        assert_eq!(s.depth(), MAX_DEPTH);
        assert_eq!(s.current(), Some(&19));
        s.retain(|p| *p != 3);
        assert_eq!(s.depth(), 3);
        assert_eq!(s.current(), Some(&2));
    }
}
