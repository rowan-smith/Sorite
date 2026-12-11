//! Snippet tab stops and live templates for the native editor (NF-013),
//! as the WebView editor has them (src/editor/snippets.ts, semantics.ts).
//!
//! The core expands snippets and templates and says where their tab stops
//! are, as char ranges of the revision it produced
//! ([`Ide::snippet_fields`]); from then on the editor keeps the stops
//! itself. A [`Snippet`] holds them as UTF-16 offsets and carries them
//! through every later edit with the core's change feed, so text typed in
//! a stop grows that stop. Tab and Shift+Tab select the next or previous
//! stop (a stop that appears in several places becomes several
//! selections, so typing edits them together). Escape, a caret moved out
//! of the current stop, or reaching the last stop (the exit) ends it.
//!
//! [`live_template_at`] finds the live template whose prefix ends before
//! the caret, for Tab to expand.

use std::ops::Range;

use ide_core::Ide;
use ide_core::documents::DocumentId;
use ide_core::replica::{ReplicaLimits, SyncOutcome};
use ide_core::templates::TemplateInfo;
use ide_core::text::Revision;

/// Stops and places kept from one snippet (the core bounds a snippet's
/// fields already; this bounds what a frame paints and maps).
pub const MAX_STOPS: usize = 64;
pub const MAX_PLACES: usize = 64;

/// A tab-stop session in one document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snippet {
    pub doc: DocumentId,
    /// The core revision the session started at (it is not started twice
    /// for the same expansion).
    pub started: u64,
    /// The revision `stops` are offsets of.
    revision: u64,
    /// Every stop's places as UTF-16 `(start, end)`, in visiting order;
    /// the last is the exit.
    stops: Vec<Vec<(usize, usize)>>,
    index: usize,
}

impl Snippet {
    /// The session the core just started in `id`, if it has one at the
    /// current revision.
    pub fn from_core(ide: &Ide, id: DocumentId) -> Option<Self> {
        let fields = ide.snippet_fields(id)?;
        let t = &ide.document(id)?.text;
        let len = t.len_chars();
        let utf16 = |c: usize| t.char_to_utf16_offset(c.min(len));
        let stops: Vec<Vec<(usize, usize)>> = fields
            .fields
            .iter()
            .take(MAX_STOPS)
            .map(|places| {
                places
                    .iter()
                    .take(MAX_PLACES)
                    .map(|r| (utf16(r.start), utf16(r.end.max(r.start))))
                    .collect()
            })
            .collect();
        (stops.len() > 1).then_some(Self {
            doc: id,
            started: fields.revision.0,
            revision: fields.revision.0,
            stops,
            index: 0,
        })
    }

    /// Which stop is selected, from 0.
    pub fn index(&self) -> usize {
        self.index
    }

    /// Carry the stops to the current text. `false` when they cannot be
    /// (the feed no longer reaches back): the session ends.
    pub fn follow(&mut self, ide: &mut Ide) -> bool {
        let Some(current) = ide.document(self.doc).map(|d| d.revision().0) else {
            return false;
        };
        if current == self.revision {
            return true;
        }
        match ide.sync_replica(
            self.doc,
            Revision(self.revision),
            None,
            Vec::new(),
            ReplicaLimits::default(),
        ) {
            Ok(SyncOutcome::Behind { changes, .. }) => {
                for c in &changes {
                    let grow = c.insert.encode_utf16().count();
                    let shift = |o: usize| o - (c.to_utf16 - c.from_utf16) + grow;
                    for (a, b) in self.stops.iter_mut().flatten() {
                        // A place's start keeps left of an insert at it and
                        // its end takes it, so typing in a stop grows it.
                        *a = if *a <= c.from_utf16 {
                            *a
                        } else if *a >= c.to_utf16 {
                            shift(*a)
                        } else {
                            c.from_utf16
                        };
                        *b = if *b < c.from_utf16 {
                            *b
                        } else if *b >= c.to_utf16 {
                            shift(*b)
                        } else {
                            c.from_utf16 + grow
                        };
                    }
                }
                self.revision = current;
                true
            }
            Ok(SyncOutcome::Applied(_)) => {
                self.revision = current;
                true
            }
            _ => false,
        }
    }

    fn chars(&self, ide: &Ide, places: &[(usize, usize)]) -> Vec<Range<usize>> {
        let Some(doc) = ide.document(self.doc) else {
            return Vec::new();
        };
        let t = &doc.text;
        let at = |o: usize| {
            t.checked_utf16_offset_to_char(o.min(t.len_utf16()))
                .unwrap_or(t.len_chars())
        };
        places.iter().map(|&(a, b)| at(a)..at(b)).collect()
    }

    /// The places of every stop but the exit, as char ranges, to mark.
    /// Call [`Snippet::follow`] first.
    pub fn fields(&self, ide: &Ide) -> Vec<Range<usize>> {
        let last = self.stops.len().saturating_sub(1);
        self.stops[..last]
            .iter()
            .flat_map(|s| self.chars(ide, s))
            .filter(|r| r.end > r.start)
            .collect()
    }

    /// Whether every caret (char offset) is in a place of the current
    /// stop: a caret moved out of it ends the session.
    pub fn holds(&self, ide: &Ide, carets: &[usize]) -> bool {
        let current = self.chars(ide, &self.stops[self.index]);
        carets
            .iter()
            .all(|c| current.iter().any(|r| r.start <= *c && *c <= r.end))
    }

    /// Select the stop `delta` away (clamped to the first): its places as
    /// char `(anchor, head)` selections, primary first, and whether that
    /// was the exit (the session ends there). Call [`Snippet::follow`]
    /// first.
    pub fn step(&mut self, ide: &Ide, delta: isize) -> (Vec<(usize, usize)>, bool) {
        let last = self.stops.len() - 1;
        self.index = self.index.saturating_add_signed(delta).min(last);
        let places = self.chars(ide, &self.stops[self.index]);
        let sels = places.iter().map(|r| (r.start, r.end)).collect();
        (sels, self.index == last)
    }
}

/// Replace `range` (chars) with template `index` through the core (one
/// undo step), give the view the core's selections (the first stop) and
/// start the tab-stop session when the template has stops.
pub fn expand(
    ide: &mut Ide,
    id: DocumentId,
    view: &mut ide_editor_view::View,
    index: usize,
    range: Range<usize>,
) -> Result<Option<Snippet>, String> {
    crate::doc::push_selections(ide, id, view);
    ide.expand_template(id, index, range)?;
    crate::doc::pull_selections(ide, id, view);
    Ok(Snippet::from_core(ide, id))
}

fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The live template whose prefix ends `before` (the line up to the
/// caret): the longest that starts with a word character and is not the
/// tail of a longer word. Surround-only built-ins (brackets, quotes) never
/// match.
pub fn live_template_at<'a>(
    before: &str,
    templates: &'a [TemplateInfo],
) -> Option<&'a TemplateInfo> {
    templates
        .iter()
        .filter(|t| t.prefix.chars().next().is_some_and(word) && before.ends_with(&t.prefix))
        .filter(|t| {
            !before[..before.len() - t.prefix.len()]
                .chars()
                .next_back()
                .is_some_and(word)
        })
        .max_by_key(|t| t.prefix.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(index: usize, prefix: &str) -> TemplateInfo {
        TemplateInfo {
            index,
            prefix: prefix.into(),
            description: String::new(),
            surround: false,
        }
    }

    #[test]
    fn live_templates_match_whole_words_and_prefer_the_longest() {
        let list = [info(0, "fn"), info(1, "pfn"), info(2, "("), info(3, "todo")];
        assert_eq!(live_template_at("    fn", &list).map(|t| t.index), Some(0));
        assert_eq!(live_template_at("pfn", &list).map(|t| t.index), Some(1));
        // The tail of a longer word is not a prefix.
        assert_eq!(live_template_at("xtodo", &list), None);
        assert_eq!(live_template_at("a.todo", &list).map(|t| t.index), Some(3));
        // Surround built-ins start with no word character.
        assert_eq!(live_template_at("(", &list), None);
        assert_eq!(live_template_at("", &list), None);
    }
}
