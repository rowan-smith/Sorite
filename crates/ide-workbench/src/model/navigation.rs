//! Navigation history (P4-011): back and forward through the places the
//! person jumped between (definitions, references, search results, other
//! files), across documents, editor groups and contributed (virtual) tabs.
//! Bounded ([`MAX_HISTORY`]) and kept with the folder's session, so it
//! survives a restart; a renamed file's places follow it and places in
//! files that are gone are skipped.
//!
//! A jump records where the person was and where they landed. Going back
//! first remembers the current place (so forward returns to it, caret
//! included), then steps to the previous place that is still available.

use std::path::Path;

use ide_core::workspace_session::{HistorySession, MAX_HISTORY, PlaceSession, TabSession};

/// Lines apart within one file that still count as the same place.
pub const SAME_PLACE_LINES: u32 = 10;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NavigationHistory {
    places: Vec<PlaceSession>,
    /// Index of the current place (meaningless while `places` is empty).
    at: usize,
}

fn line_of(tab: &TabSession) -> Option<u32> {
    match tab {
        TabSession::File { cursor, .. } => cursor.map(|(line, _)| line),
        TabSession::Contributed { .. } => None,
    }
}

/// Whether two places are one stop: the same tab, and for a file, lines
/// close together.
fn same_place(a: &PlaceSession, b: &PlaceSession) -> bool {
    match (&a.tab, &b.tab) {
        (TabSession::File { path: pa, .. }, TabSession::File { path: pb, .. }) => {
            pa == pb
                && line_of(&a.tab)
                    .zip(line_of(&b.tab))
                    .is_none_or(|(x, y)| x.abs_diff(y) <= SAME_PLACE_LINES)
        }
        (ta, tb) => ta == tb,
    }
}

impl NavigationHistory {
    pub fn from_session(session: &HistorySession) -> Self {
        let h = ide_core::workspace_session::bounded_history(session.clone());
        Self {
            places: h.places,
            at: h.at,
        }
    }

    pub fn to_session(&self) -> HistorySession {
        HistorySession {
            places: self.places.clone(),
            at: self.at,
        }
    }

    pub fn len(&self) -> usize {
        self.places.len()
    }

    pub fn is_empty(&self) -> bool {
        self.places.is_empty()
    }

    /// The current place, if any.
    pub fn current(&self) -> Option<&PlaceSession> {
        self.places.get(self.at)
    }

    /// A jump from `from` (where the person was, if anywhere) to `to`:
    /// places ahead of the current one are dropped, as in a browser.
    pub fn jump(&mut self, from: Option<PlaceSession>, to: PlaceSession) {
        if !self.places.is_empty() {
            self.places.truncate(self.at + 1);
        }
        for place in from.into_iter().chain([to]) {
            match self.places.last_mut() {
                // The same stop: keep the newer caret.
                Some(last) if same_place(last, &place) => *last = place,
                _ => self.places.push(place),
            }
        }
        if self.places.len() > MAX_HISTORY {
            let cut = self.places.len() - MAX_HISTORY;
            self.places.drain(..cut);
        }
        self.at = self.places.len().saturating_sub(1);
    }

    pub fn can_go_back(&self) -> bool {
        !self.places.is_empty() && self.at > 0
    }

    pub fn can_go_forward(&self) -> bool {
        self.at + 1 < self.places.len()
    }

    /// Step back from `current` (where the person is now) to the previous
    /// place for which `available` holds; `None` when there is none (the
    /// history is unchanged then).
    pub fn back(
        &mut self,
        current: Option<PlaceSession>,
        available: impl Fn(&PlaceSession) -> bool,
    ) -> Option<PlaceSession> {
        self.step(current, available, false)
    }

    /// Step forward, the same way.
    pub fn forward(
        &mut self,
        current: Option<PlaceSession>,
        available: impl Fn(&PlaceSession) -> bool,
    ) -> Option<PlaceSession> {
        self.step(current, available, true)
    }

    fn step(
        &mut self,
        current: Option<PlaceSession>,
        available: impl Fn(&PlaceSession) -> bool,
        forward: bool,
    ) -> Option<PlaceSession> {
        if self.places.is_empty() {
            return None;
        }
        // Where the person is now replaces the current stop (or, when
        // they moved elsewhere since, becomes a stop of its own).
        if let Some(here) = current {
            if same_place(&self.places[self.at], &here) {
                self.places[self.at] = here;
            } else if !forward {
                self.places.truncate(self.at + 1);
                self.places.push(here);
                self.at = self.places.len() - 1;
            }
        }
        let mut i = self.at;
        loop {
            i = if forward {
                if i + 1 >= self.places.len() {
                    return None;
                }
                i + 1
            } else {
                i.checked_sub(1)?
            };
            if available(&self.places[i]) {
                self.at = i;
                return Some(self.places[i].clone());
            }
        }
    }

    /// A file or folder was renamed: its places follow it.
    pub fn renamed(&mut self, old: &Path, new: &Path) {
        for place in &mut self.places {
            if let TabSession::File { path, .. } = &mut place.tab
                && let Ok(rest) = path.strip_prefix(old)
            {
                *path = if rest.as_os_str().is_empty() {
                    new.to_path_buf()
                } else {
                    new.join(rest)
                };
            }
        }
    }

    /// A file or folder was deleted: its places go.
    pub fn removed(&mut self, gone: &Path) {
        let mut at = self.at;
        let mut i = 0;
        self.places.retain(|place| {
            let keep =
                !matches!(&place.tab, TabSession::File { path, .. } if path.starts_with(gone));
            if !keep && i < self.at {
                at = at.saturating_sub(1);
            }
            i += 1;
            keep
        });
        self.at = at.min(self.places.len().saturating_sub(1));
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// `/w/…` as an absolute path on this platform (`C:\w\…` on
    /// Windows, where `/w` is not absolute).
    fn native(path: &str) -> PathBuf {
        if cfg!(windows) && path.starts_with('/') {
            PathBuf::from(format!("C:{}", path.replace('/', "\\")))
        } else {
            PathBuf::from(path)
        }
    }

    fn file(path: &str, line: u32) -> PlaceSession {
        PlaceSession {
            group: 0,
            tab: TabSession::File {
                path: native(path),
                cursor: Some((line, 0)),
                top_line: 0,
                folds: Vec::new(),
            },
        }
    }

    fn path_of(p: &PlaceSession) -> (String, u32) {
        match &p.tab {
            TabSession::File { path, cursor, .. } => {
                let shown = path.display().to_string().replace('\\', "/");
                let shown = shown.strip_prefix("C:").map(str::to_owned).unwrap_or(shown);
                (shown, cursor.unwrap().0)
            }
            TabSession::Contributed { token, .. } => (token.clone(), 0),
        }
    }

    const ALL: fn(&PlaceSession) -> bool = |_| true;

    #[test]
    fn back_and_forward_across_files_groups_and_virtual_tabs() {
        let mut h = NavigationHistory::default();
        h.jump(Some(file("/w/a.rs", 3)), file("/w/b.rs", 40));
        let preview = PlaceSession {
            group: 1,
            tab: TabSession::Contributed {
                tab_type: "sorite.markdown.preview".into(),
                token: "README.md".into(),
            },
        };
        h.jump(Some(file("/w/b.rs", 42)), preview.clone());
        assert_eq!(h.len(), 3);
        assert!(h.can_go_back() && !h.can_go_forward());
        // Back to b.rs at the caret the person left it (42, the same stop).
        let back = h.back(Some(preview.clone()), ALL).unwrap();
        assert_eq!(path_of(&back), ("/w/b.rs".into(), 42));
        let back = h.back(Some(back), ALL).unwrap();
        assert_eq!(path_of(&back), ("/w/a.rs".into(), 3));
        assert!(h.back(Some(back.clone()), ALL).is_none());
        let fwd = h.forward(Some(back), ALL).unwrap();
        assert_eq!(path_of(&fwd), ("/w/b.rs".into(), 42));
        let fwd = h.forward(Some(fwd), ALL).unwrap();
        assert_eq!(fwd, preview);
        assert!(h.forward(Some(fwd), ALL).is_none());
    }

    #[test]
    fn going_back_from_elsewhere_keeps_where_the_person_was() {
        let mut h = NavigationHistory::default();
        h.jump(Some(file("/w/a.rs", 3)), file("/w/b.rs", 40));
        // The person scrolled far away in b.rs and goes back: that place
        // becomes a stop, so forward returns to it.
        let back = h.back(Some(file("/w/b.rs", 200)), ALL).unwrap();
        assert_eq!(path_of(&back), ("/w/b.rs".into(), 40));
        let back = h.back(Some(back), ALL).unwrap();
        assert_eq!(path_of(&back), ("/w/a.rs".into(), 3));
        let fwd = h.forward(Some(back), ALL).unwrap();
        assert_eq!(path_of(&fwd), ("/w/b.rs".into(), 40));
        let fwd = h.forward(Some(fwd), ALL).unwrap();
        assert_eq!(path_of(&fwd), ("/w/b.rs".into(), 200));
        // A new jump drops what was ahead.
        h.back(Some(fwd), ALL);
        h.jump(None, file("/w/c.rs", 1));
        assert!(!h.can_go_forward());
        assert_eq!(path_of(h.current().unwrap()), ("/w/c.rs".into(), 1));
    }

    #[test]
    fn renamed_files_are_followed_and_deleted_ones_skipped_or_dropped() {
        let mut h = NavigationHistory::default();
        h.jump(Some(file("/w/src/a.rs", 3)), file("/w/src/b.rs", 40));
        h.jump(None, file("/w/c.rs", 1));
        h.renamed(&native("/w/src"), &native("/w/lib"));
        // b.rs is gone but not reported (deleted outside): skipped.
        let available = |p: &PlaceSession| path_of(p).0 != "/w/lib/b.rs";
        let back = h.back(None, available).unwrap();
        assert_eq!(path_of(&back), ("/w/lib/a.rs".into(), 3));
        // Reported deletion: its places go and the position follows.
        h.removed(&native("/w/lib/b.rs"));
        assert_eq!(h.len(), 2);
        assert_eq!(path_of(h.current().unwrap()), ("/w/lib/a.rs".into(), 3));
        assert_eq!(
            path_of(&h.forward(None, ALL).unwrap()),
            ("/w/c.rs".into(), 1)
        );
    }

    #[test]
    fn bounded_and_kept_with_the_session() {
        let mut h = NavigationHistory::default();
        for i in 0..(MAX_HISTORY as u32 + 20) {
            h.jump(None, file(&format!("/w/{i}.rs"), 0));
        }
        assert_eq!(h.len(), MAX_HISTORY);
        assert_eq!(path_of(&h.places[0]).0, "/w/20.rs");
        h.back(None, ALL);
        let again = NavigationHistory::from_session(&h.to_session());
        assert_eq!(again, h);
        // A damaged session (relative path, index past the end) is cleaned.
        let damaged = HistorySession {
            places: vec![file("relative.rs", 0), file("/w/x.rs", 0)],
            at: 9,
        };
        let h = NavigationHistory::from_session(&damaged);
        assert_eq!(h.len(), 1);
        assert_eq!(h.at, 0);
    }
}
