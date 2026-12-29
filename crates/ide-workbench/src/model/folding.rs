//! Folding for the native editor (NF-013, P4-023): the language server's
//! folding ranges when it has given them, the syntax tree's runs of
//! comments and imports and its region markers, and otherwise
//! indentation. Each fold may have a kind (comment, imports, region) for
//! the commands that fold every block of a kind. Presentation only: the text stays whole in the core; a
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
pub use ide_core::languages::FoldKind;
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
    /// Line -> whether it can fold (the gutter asks for every visible
    /// line every frame; without the server, answering reads lines).
    /// Cleared with `ends`, bounded the same way.
    foldable: RefCell<HashMap<usize, bool>>,
    /// Line -> its indentation (`None`: blank), for the tab width in
    /// `indent_tab`: fold markers and indentation guides read the same
    /// lines every frame. Cleared with `ends`, bounded the same way.
    indents: RefCell<HashMap<usize, Option<usize>>>,
    indent_tab: std::cell::Cell<usize>,
    /// The server's ranges by first line, with their kinds (the latest
    /// answer, possibly for an older revision until it answers again).
    server: Option<BTreeMap<usize, (usize, Option<FoldKind>)>>,
    server_rev: u64,
    /// The syntax tree's folds by first line (comments, imports,
    /// regions), the latest answer, and the revision last asked about.
    syntax: Option<BTreeMap<usize, (usize, FoldKind)>>,
    syntax_rev: u64,
    syntax_asked: Option<u64>,
    /// How often the person chose anew who answers, when last seen.
    owners: u64,
    /// When the text last changed, and the revision last asked about.
    changed_at: Option<Instant>,
    asked: Option<u64>,
    /// Header lines folded in the view being drawn (for its gutter).
    folded: RefCell<Vec<usize>>,
    /// A large document: no indentation blocks (Fold All would scan the
    /// whole text), only the server's or the syntax tree's, which large
    /// documents do not have either.
    large: bool,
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
    /// Fold every block of one kind.
    FoldKind(FoldKind),
}

/// The command for a command id.
pub fn fold_command(id: &str) -> Option<FoldCommand> {
    Some(match id {
        "editor.fold" => FoldCommand::Fold,
        "editor.unfold" => FoldCommand::Unfold,
        "editor.foldAll" => FoldCommand::FoldAll,
        "editor.unfoldAll" => FoldCommand::UnfoldAll,
        "editor.foldComments" => FoldCommand::FoldKind(FoldKind::Comment),
        "editor.foldImports" => FoldCommand::FoldKind(FoldKind::Imports),
        "editor.foldRegions" => FoldCommand::FoldKind(FoldKind::Region),
        _ => return None,
    })
}

impl Folding {
    /// Take the core's state for this frame: a new revision clears the
    /// cache; a new server answer replaces the old one; after a typing
    /// pause the server is asked again. Cheap when nothing changed.
    pub fn update(&mut self, ide: &mut Ide, id: DocumentId, now: Instant) {
        let Some((rev, large)) = ide.document(id).map(|d| (d.revision().0, d.is_large())) else {
            return;
        };
        if large != self.large {
            self.large = large;
            self.ends.borrow_mut().clear();
            self.foldable.borrow_mut().clear();
        }
        if rev != self.rev {
            self.rev = rev;
            self.ends.borrow_mut().clear();
            self.foldable.borrow_mut().clear();
            self.indents.borrow_mut().clear();
            self.changed_at = Some(now);
        }
        let owners = ide.semantic_refreshes(id).owners;
        if owners != self.owners {
            self.owners = owners;
            self.server = None;
            self.server_rev = u64::MAX;
            self.asked = None;
            self.ends.borrow_mut().clear();
            self.foldable.borrow_mut().clear();
            self.indents.borrow_mut().clear();
        }
        if let Some(folds) = ide.folds(id)
            && folds.revision.0 != self.server_rev
        {
            self.server_rev = folds.revision.0;
            let mut map = BTreeMap::new();
            for f in &folds.folds {
                let (start, end) = (f.start_line as usize, f.end_line as usize);
                if end > start {
                    let kind = f.kind.as_deref().and_then(FoldKind::from_lsp);
                    let e = map.entry(start).or_insert((end, kind));
                    if end > e.0 {
                        *e = (end, kind.or(e.1));
                    }
                }
            }
            self.server = Some(map);
            self.ends.borrow_mut().clear();
            self.foldable.borrow_mut().clear();
            self.indents.borrow_mut().clear();
        }
        if let Some(folds) = ide.syntax_folds(id)
            && (self.syntax.is_none() || self.syntax_rev != rev)
        {
            self.syntax_rev = rev;
            let mut map = BTreeMap::new();
            for f in &folds.folds {
                let e = map.entry(f.start_line).or_insert((f.end_line, f.kind));
                if f.end_line > e.0 {
                    *e = (f.end_line, f.kind);
                }
            }
            self.syntax = Some(map);
            self.ends.borrow_mut().clear();
            self.foldable.borrow_mut().clear();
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
        if paused
            && self.syntax_asked != Some(rev)
            && (self.syntax.is_none() || self.syntax_rev != rev)
        {
            self.syntax_asked = Some(rev);
            ide.request_syntax_folds(id);
        }
    }

    /// Whether the syntax tree's folds for the current revision have
    /// arrived.
    pub fn syntax_current(&self) -> bool {
        self.syntax.is_some() && self.syntax_rev == self.rev
    }

    /// The kind of the block starting at `line`, if it has one.
    pub fn kind(&self, line: usize) -> Option<FoldKind> {
        if let Some(&(_, kind)) = self.server.as_ref().and_then(|m| m.get(&line))
            && kind.is_some()
        {
            return kind;
        }
        self.syntax.as_ref()?.get(&line).map(|&(_, k)| k)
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
            FoldCommand::FoldKind(kind) => {
                let last = src.len_lines().saturating_sub(1);
                let mut starts: Vec<usize> = Vec::new();
                if let Some(map) = &self.server {
                    starts.extend(
                        map.iter()
                            .filter(|(_, (_, k))| *k == Some(kind))
                            .map(|(l, _)| *l),
                    );
                }
                if let Some(map) = &self.syntax {
                    starts.extend(map.iter().filter(|(_, (_, k))| *k == kind).map(|(l, _)| *l));
                }
                starts.sort_unstable();
                starts.dedup();
                let mut all = view.folds().to_vec();
                for line in starts {
                    if let Some(end) = self.end(src, line, tab).map(|e| e.min(last))
                        && self.kind(line) == Some(kind)
                        && view.fold_under(line).is_none()
                        && !all.iter().any(|r| r.contains(&line))
                    {
                        all.push(line + 1..end + 1);
                    }
                }
                view.set_folds(all);
            }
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
        let server = self.asked != Some(self.rev) && self.server_rev != self.rev;
        let syntax = self.syntax_asked != Some(self.rev) && self.syntax_rev != self.rev;
        match self.changed_at {
            Some(t) if server || syntax => Some(t + ASK_AFTER),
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
        let end = self.known_end(line).map_or_else(
            || {
                if self.server.is_some() || self.large {
                    None
                } else {
                    indent_fold_end(src, line, tab)
                }
            },
            |e| Some(e.min(last)).filter(|&e| e > line),
        );
        let mut ends = self.ends.borrow_mut();
        if ends.len() >= CACHE_LINES {
            ends.clear();
        }
        ends.insert(line, end);
        end
    }

    /// The last line of the block the server or the syntax tree starts at
    /// `line` (the server's when both have one).
    fn known_end(&self, line: usize) -> Option<usize> {
        self.server
            .as_ref()
            .and_then(|m| m.get(&line))
            .map(|&(e, _)| e)
            .or_else(|| self.syntax.as_ref()?.get(&line).map(|&(e, _)| e))
    }

    /// Whether `line` can fold: [`Folding::end`] is `Some`, without
    /// scanning an indented block to its end.
    pub fn can_fold(&self, src: &dyn Source, line: usize, tab: usize) -> bool {
        if let Some(&end) = self.ends.borrow().get(&line) {
            return end.is_some();
        }
        self.follow_tab(tab);
        if let Some(&can) = self.foldable.borrow().get(&line) {
            return can;
        }
        let last = src.len_lines().saturating_sub(1);
        let can = match self.known_end(line) {
            Some(e) => e.min(last) > line,
            None if self.server.is_some() || self.large => false,
            None => self.indent_folds(src, line, tab),
        };
        let mut foldable = self.foldable.borrow_mut();
        if foldable.len() >= CACHE_LINES {
            foldable.clear();
        }
        foldable.insert(line, can);
        can
    }

    /// The indentation of `line` in columns, or `None` for a blank line
    /// ([`ide_editor_view::structure::indent_of`]), remembered until the
    /// text or the tab width changes.
    pub fn indent(&self, src: &dyn Source, line: usize, tab: usize) -> Option<usize> {
        self.follow_tab(tab);
        if let Some(&i) = self.indents.borrow().get(&line) {
            return i;
        }
        let i = ide_editor_view::structure::indent_of(src, line, tab);
        let mut indents = self.indents.borrow_mut();
        if indents.len() >= CACHE_LINES {
            indents.clear();
        }
        indents.insert(line, i);
        i
    }

    /// Indentation is counted in columns of this tab width: another width
    /// forgets what was remembered.
    fn follow_tab(&self, tab: usize) {
        if self.indent_tab.get() != tab {
            self.indent_tab.set(tab);
            self.indents.borrow_mut().clear();
            self.foldable.borrow_mut().clear();
        }
    }

    /// [`ide_editor_view::structure::indent_folds`] on remembered
    /// indentation: the next line with text is indented deeper.
    fn indent_folds(&self, src: &dyn Source, line: usize, tab: usize) -> bool {
        let Some(base) = self.indent(src, line, tab) else {
            return false;
        };
        let lines = src.len_lines();
        (line + 1..lines.min(line + 1 + ide_editor_view::structure::MAX_FOLD_SCAN))
            .find_map(|n| self.indent(src, n, tab))
            .is_some_and(|indent| indent > base)
    }

    /// The columns an indentation guide reaches on `line`: its own
    /// indentation, or for a blank line the smaller of the nearest lines
    /// with text above and below (within `reach` lines).
    pub fn guide_columns(&self, src: &dyn Source, line: usize, tab: usize, reach: usize) -> usize {
        if let Some(cols) = self.indent(src, line, tab) {
            return cols;
        }
        let before = (line.saturating_sub(reach)..line)
            .rev()
            .find_map(|l| self.indent(src, l, tab))
            .unwrap_or(0);
        let after = (line + 1..src.len_lines().min(line + 1 + reach))
            .find_map(|l| self.indent(src, l, tab))
            .unwrap_or(0);
        before.min(after)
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

#[cfg(test)]
mod tests {
    use super::*;
    use ide_editor_view::structure::{indent_folds, indent_of};
    use ide_editor_view::testing::Lines;

    #[test]
    fn what_is_remembered_of_lines_is_bounded() {
        let text = "a:\n    b\n".repeat(CACHE_LINES);
        let src = Lines::new(&text);
        let folding = Folding::default();
        for line in 0..src.len_lines() {
            let end = folding.end(&src, line, 4);
            assert_eq!(
                end,
                (line % 2 == 0 && line + 1 < src.len_lines()).then_some(line + 1)
            );
            folding.can_fold(&src, line, 4);
            assert!(folding.ends.borrow().len() <= CACHE_LINES);
            assert!(folding.foldable.borrow().len() <= CACHE_LINES);
        }
    }

    #[test]
    fn remembered_indentation_answers_as_the_text_does() {
        let text = "fn a() {\n\tlet x = 1;\n\n    if x {\n        y();\n\n    }\n}\n\n  tail";
        let src = Lines::new(text);
        let folding = Folding::default();
        for tab in [4, 8, 4, 2] {
            for line in 0..src.len_lines() {
                assert_eq!(folding.indent(&src, line, tab), indent_of(&src, line, tab));
                assert_eq!(
                    folding.can_fold(&src, line, tab),
                    indent_folds(&src, line, tab),
                    "line {line}, tab {tab}"
                );
                // Twice: the remembered answer is the same.
                assert_eq!(
                    folding.can_fold(&src, line, tab),
                    indent_folds(&src, line, tab)
                );
            }
        }
        // A blank line's guide reaches the shallower of its neighbours.
        assert_eq!(folding.guide_columns(&src, 2, 4, 50), 4);
        assert_eq!(folding.guide_columns(&src, 5, 4, 50), 4);
        assert_eq!(folding.guide_columns(&src, 8, 4, 50), 0);
    }
}
