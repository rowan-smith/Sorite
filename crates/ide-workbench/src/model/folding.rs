//! Folding for the native editor (NF-013), as the WebView editor folds:
//! the language server's folding ranges when it has given them, otherwise
//! indentation. Presentation only: the text stays whole in the core; a
//! fold is a range of hidden lines in a view.
//!
//! [`Folding`] holds what a frame asks about: which lines can fold and how
//! far, cached per document revision, and the last server answer. Folds
//! that a view holds are carried across edits with [`map_folds`], through
//! the core's change feed, so a fold stays on its block while text above
//! it changes.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::time::{Duration, Instant};

use ide_core::Ide;
use ide_core::documents::DocumentId;
use ide_core::replica::{ReplicaLimits, SyncOutcome};
use ide_core::text::Revision;
use ide_editor_view::Source;
use ide_editor_view::structure::indent_fold_end;

use crate::doc::{char_to_pos, pos_to_char};

/// Typing pause before the server's folding ranges are asked for again
/// (the WebView editor asks with the outline, after a pause).
pub const ASK_AFTER: Duration = Duration::from_millis(600);

/// Lines whose answer is cached; more and the cache starts again (a view
/// asks about the lines it shows).
const CACHE_LINES: usize = 4096;

/// Folding state of one document's editor.
#[derive(Debug, Default)]
pub struct Folding {
    /// Revision the cache is for.
    rev: u64,
    /// Line -> last line it folds (`None`: cannot fold).
    ends: RefCell<HashMap<usize, Option<usize>>>,
    /// The server's ranges by first line (the latest answer, possibly for
    /// an older revision until it answers again).
    server: Option<BTreeMap<usize, usize>>,
    server_rev: u64,
    /// When the text last changed, and the revision last asked about.
    changed_at: Option<Instant>,
    asked: Option<u64>,
    /// Header lines folded in the view being drawn (for its gutter).
    folded: RefCell<Vec<usize>>,
}

/// A folding command (CodeMirror's fold keymap in the WebView editor).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoldCommand {
    /// Fold the block at each caret (or the innermost one around it).
    Fold,
    /// Unfold the folds at each caret.
    Unfold,
    FoldAll,
    UnfoldAll,
}

/// The command for a command id.
pub fn fold_command(id: &str) -> Option<FoldCommand> {
    Some(match id {
        "editor.fold" => FoldCommand::Fold,
        "editor.unfold" => FoldCommand::Unfold,
        "editor.foldAll" => FoldCommand::FoldAll,
        "editor.unfoldAll" => FoldCommand::UnfoldAll,
        _ => return None,
    })
}

impl Folding {
    /// Take the core's state for this frame: a new revision clears the
    /// cache; a new server answer replaces the old one; after a typing
    /// pause the server is asked again. Cheap when nothing changed.
    pub fn update(&mut self, ide: &mut Ide, id: DocumentId, now: Instant) {
        let Some(rev) = ide.document(id).map(|d| d.revision().0) else {
            return;
        };
        if rev != self.rev {
            self.rev = rev;
            self.ends.borrow_mut().clear();
            self.changed_at = Some(now);
        }
        if let Some(folds) = ide.folds(id)
            && folds.revision.0 != self.server_rev
        {
            self.server_rev = folds.revision.0;
            let mut map = BTreeMap::new();
            for f in &folds.folds {
                let (start, end) = (f.start_line as usize, f.end_line as usize);
                if end > start {
                    let e = map.entry(start).or_insert(end);
                    *e = (*e).max(end);
                }
            }
            self.server = Some(map);
            self.ends.borrow_mut().clear();
        }
        let paused = self
            .changed_at
            .is_none_or(|t| now.duration_since(t) >= ASK_AFTER);
        if paused && self.asked != Some(rev) && self.server_rev != rev {
            self.asked = Some(rev);
            // Servers without folding ranges answer nothing; indentation
            // stays. Errors are the same as no answer.
            let _ = ide.request_folds(id);
        }
    }

    /// Tell the gutter which lines `view` shows folded.
    pub fn show_folded(&self, folds: &[Range<usize>]) {
        let mut folded = self.folded.borrow_mut();
        folded.clear();
        folded.extend(folds.iter().map(|r| r.start - 1));
    }

    /// Whether the view being drawn shows `line` folded.
    pub fn is_folded(&self, line: usize) -> bool {
        self.folded.borrow().contains(&line)
    }

    /// Carry out `command` in `view`.
    pub fn run(
        &self,
        view: &mut ide_editor_view::View,
        src: &dyn Source,
        tab: usize,
        command: FoldCommand,
    ) {
        use ide_editor_view::structure::MAX_FOLD_SCAN;
        match command {
            FoldCommand::Fold => {
                for line in view.caret_lines() {
                    if let Some((h, e)) = self.around(src, line, tab, MAX_FOLD_SCAN)
                        && view.fold_under(h).is_none()
                    {
                        view.fold(h, e);
                    }
                }
            }
            FoldCommand::Unfold => {
                for line in view.caret_lines() {
                    view.unfold(line);
                }
            }
            FoldCommand::FoldAll => {
                let mut folds = Vec::new();
                let mut line = 0;
                let lines = src.len_lines();
                while line < lines {
                    match self.end(src, line, tab) {
                        Some(e) => {
                            folds.push(line + 1..e + 1);
                            line = e + 1;
                        }
                        None => line += 1,
                    }
                }
                let mut all = view.folds().to_vec();
                all.extend(folds);
                view.set_folds(all);
            }
            FoldCommand::UnfoldAll => view.unfold_all(),
        }
    }

    /// Fold or unfold the block of `line` (a click on its gutter marker).
    pub fn toggle(
        &self,
        view: &mut ide_editor_view::View,
        src: &dyn Source,
        tab: usize,
        line: usize,
    ) {
        if view.fold_under(line).is_some() {
            view.unfold(line);
        } else if let Some(end) = self.end(src, line, tab) {
            view.fold(line, end);
        }
    }

    /// When [`Folding::update`] wants to run again (the end of a typing
    /// pause), for the host's next wake-up.
    pub fn next_update(&self) -> Option<Instant> {
        match (self.changed_at, self.asked) {
            (Some(t), asked) if asked != Some(self.rev) && self.server_rev != self.rev => {
                Some(t + ASK_AFTER)
            }
            _ => None,
        }
    }

    /// The last line that `line` folds, if it can fold: the server's range
    /// starting there, or (when the server gave none) the indented block.
    pub fn end(&self, src: &dyn Source, line: usize, tab: usize) -> Option<usize> {
        if let Some(&end) = self.ends.borrow().get(&line) {
            return end;
        }
        let last = src.len_lines().saturating_sub(1);
        let end = match &self.server {
            Some(map) => map.get(&line).map(|&e| e.min(last)).filter(|&e| e > line),
            None => indent_fold_end(src, line, tab),
        };
        let mut ends = self.ends.borrow_mut();
        if ends.len() >= CACHE_LINES {
            ends.clear();
        }
        ends.insert(line, end);
        end
    }

    /// Whether `line` can fold: [`Folding::end`] is `Some`, without
    /// scanning an indented block to its end.
    pub fn can_fold(&self, src: &dyn Source, line: usize, tab: usize) -> bool {
        if let Some(&end) = self.ends.borrow().get(&line) {
            return end.is_some();
        }
        let last = src.len_lines().saturating_sub(1);
        match &self.server {
            Some(map) => map.get(&line).is_some_and(|&e| e.min(last) > line),
            None => ide_editor_view::structure::indent_folds(src, line, tab),
        }
    }

    /// The innermost foldable block holding `line`: its header and last
    /// line, looking up from `line` at most `scan` lines.
    pub fn around(
        &self,
        src: &dyn Source,
        line: usize,
        tab: usize,
        scan: usize,
    ) -> Option<(usize, usize)> {
        (line.saturating_sub(scan)..=line)
            .rev()
            .find_map(|h| self.end(src, h, tab).filter(|&e| e >= line).map(|e| (h, e)))
    }
}

/// A view's folds (hidden line ranges, as
/// [`ide_editor_view::View::folds`]) as UTF-16 offsets of the current
/// text: the end of each header line and the end of its last hidden line.
/// Kept with the revision, they let [`map_folds`] carry the folds across
/// edits.
pub fn fold_offsets(ide: &Ide, id: DocumentId, folds: &[Range<usize>]) -> Vec<(usize, usize)> {
    let Some(doc) = ide.document(id) else {
        return Vec::new();
    };
    let t = &doc.text;
    let end_of = |line: usize| {
        let p = ide_editor_view::Pos::new(line, usize::MAX);
        t.char_to_utf16_offset(pos_to_char(t, p))
    };
    folds
        .iter()
        .filter(|r| r.start > 0 && r.end > r.start)
        .map(|r| (end_of(r.start - 1), end_of(r.end - 1)))
        .collect()
}

/// Carry folds recorded by [`fold_offsets`] at revision `base` to the
/// current text through the core's change feed: text typed at the end of
/// a header stays on the header line, text added at the end of the last
/// hidden line joins the fold, and a fold whose lines collapsed into one is
/// dropped. When the feed no longer reaches back to `base`, folds are
/// dropped (they are presentation; the text is never touched).
pub fn map_folds(
    ide: &mut Ide,
    id: DocumentId,
    base: u64,
    mut offsets: Vec<(usize, usize)>,
) -> Vec<Range<usize>> {
    if offsets.is_empty() {
        return Vec::new();
    }
    let current = ide.document(id).map(|d| d.revision().0);
    if current != Some(base) {
        match ide.sync_replica(
            id,
            Revision(base),
            None,
            Vec::new(),
            ReplicaLimits::default(),
        ) {
            Ok(SyncOutcome::Behind { changes, .. }) => {
                for c in &changes {
                    let grow = c.insert.encode_utf16().count();
                    let shift = |o: usize| o - (c.to_utf16 - c.from_utf16) + grow;
                    for (a, b) in &mut offsets {
                        // The header's end keeps to the left of an insert.
                        *a = if *a <= c.from_utf16 {
                            *a
                        } else if *a >= c.to_utf16 {
                            shift(*a)
                        } else {
                            c.from_utf16
                        };
                        // The fold's end takes text added right at it.
                        *b = if *b < c.from_utf16 {
                            *b
                        } else if *b >= c.to_utf16 {
                            shift(*b)
                        } else {
                            c.from_utf16 + grow
                        };
                    }
                }
            }
            Ok(SyncOutcome::Applied(_)) => {}
            _ => return Vec::new(),
        }
    }
    let Some(doc) = ide.document(id) else {
        return Vec::new();
    };
    let t = &doc.text;
    let line_of = |o: usize| {
        let o = o.min(t.len_utf16());
        char_to_pos(
            t,
            t.checked_utf16_offset_to_char(o).unwrap_or(t.len_chars()),
        )
        .line
    };
    offsets
        .into_iter()
        .filter_map(|(a, b)| {
            let (first, last) = (line_of(a), line_of(b));
            (last > first).then(|| first + 1..last + 1)
        })
        .collect()
}
