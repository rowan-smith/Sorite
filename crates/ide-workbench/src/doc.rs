//! The shared core seen from the editor view, and intents applied to it.
//!
//! The core's document stays the only copy of the text. The view reads
//! bounded pieces through [`CoreSource`]; every edit goes back as a core
//! command or a replica transaction, and the selections of record come back
//! from the core.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use ide_core::Ide;
use ide_core::documents::{DocumentId, Severity};
use ide_core::languages::HighlightClass;
use ide_core::replica::{ReplicaChange, ReplicaLimits, ReplicaUpdate, SyncOutcome};
use ide_core::text::{Document, EditCommand, EditGroupHint, Selection, SelectionSet};
use ide_editor_view::{Change, Inlay, Intent, LineDeco, Pos, Rgba, Sel, Source, View};

const BLOCK: usize = 64;

pub fn color_of(class: HighlightClass) -> Rgba {
    use HighlightClass as H;
    let rgb: u32 = match class {
        H::Keyword => 0xcf8e6d,
        H::String | H::Escape => 0x6aab73,
        H::Comment => 0x7a7e85,
        H::Number | H::Constant => 0x2aacb8,
        H::Function | H::Constructor => 0x56a8f5,
        H::Type | H::Module => 0xbcbec4,
        H::Macro | H::Attribute => 0xb3ae60,
        H::Property | H::Label => 0xc77dbb,
        H::Tag => 0xd5b778,
        _ => 0xbcbec4,
    };
    [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 0xff]
}

/// Coloured byte ranges of one block of lines: `(line, bytes, colour)`.
type Spans = Vec<(usize, Range<usize>, Rgba)>;

/// Syntax colours of the lines the view asked about, valid for one
/// revision and one syntax result. Bounded by what a view can show.
#[derive(Debug, Default)]
pub struct DecoCache {
    rev: u64,
    blocks: HashMap<usize, Rc<Spans>>,
    /// Hints and other inserted text by line (the experiment's stand-in
    /// for a language server).
    pub inlays: HashMap<usize, Vec<Inlay>>,
    /// Syntax colours of the host's theme; [`color_of`] when absent.
    /// Call [`DecoCache::invalidate`] after changing it.
    pub palette: Option<HashMap<HighlightClass, Rgba>>,
    /// The host draws diagnostics itself (from the core's decorations).
    pub skip_diagnostics: bool,
    /// Rainbow bracket colours by depth, when the setting is on. Call
    /// [`DecoCache::invalidate`] after changing it.
    pub rainbow: Option<[Rgba; RAINBOW_COLOURS]>,
}

/// Depth colours of rainbow brackets (the WebView editor's six).
pub const RAINBOW_COLOURS: usize = 6;

/// Characters before a block scanned to know the nesting depth at its
/// start (the WebView editor's `RAINBOW_LOOKBACK`): a very long block can
/// start its colours at the wrong depth; that only changes a colour.
pub const RAINBOW_LOOKBACK: usize = 20_000;

/// Lines before a block whose strings and comments are skipped when
/// counting its depth. Further back, brackets are counted without the
/// syntax, as the WebView editor counts outside the spans it holds (about
/// a screen around the view): asking the core for the whole lookback would
/// highlight hundreds of lines again on every edit (NF-018).
pub const RAINBOW_SYNTAX_LINES: usize = 64;

/// Lines longer than this (in characters) are passed over by rainbow
/// brackets: not coloured, and not counted in the depth (two of the editor
/// view's long-line pieces).
pub const RAINBOW_MAX_LINE: usize = 4096;

/// Brackets of `lines` with their colour, as `(line, byte range, colour)`:
/// depth counted from at most [`RAINBOW_LOOKBACK`] characters before the
/// first line; brackets inside strings and comments (the core's syntax
/// spans of `lines` and [`RAINBOW_SYNTAX_LINES`] before them) skipped. The
/// WebView editor's `rainbowBrackets`.
pub fn rainbow_spans(
    ide: &Ide,
    id: DocumentId,
    lines: Range<usize>,
    colours: &[Rgba; RAINBOW_COLOURS],
) -> Spans {
    let mut out = Vec::new();
    let Some(text) = ide.document(id).map(|d| &d.text) else {
        return out;
    };
    let rope = text.rope();
    if lines.start >= rope.len_lines() || lines.is_empty() {
        return out;
    }
    let from = rope.line_to_char(lines.start);
    let to = if lines.end >= rope.len_lines() {
        rope.len_chars()
    } else {
        rope.line_to_char(lines.end)
    };
    let scan_from = from.saturating_sub(RAINBOW_LOOKBACK);
    let first_line = rope.char_to_line(scan_from);
    let syntax_from = first_line.max(lines.start.saturating_sub(RAINBOW_SYNTAX_LINES));
    let mut skip: Vec<Range<usize>> = ide
        .syntax_spans(id, syntax_from..lines.end)
        .into_iter()
        .filter(|(_, c)| {
            matches!(
                c,
                HighlightClass::String | HighlightClass::Comment | HighlightClass::Escape
            )
        })
        .map(|(r, _)| r)
        .collect();
    skip.sort_by_key(|r| r.start);
    let mut depth: usize = 0;
    let mut s = 0;
    // Line by line, so a very long line (minified code, data) is passed
    // over whole: neither coloured nor counted. Scanning it would read the
    // whole line on every edit, where the WebView colours only the window
    // CodeMirror draws (H04).
    let mut line = first_line;
    while line < lines.end && line < rope.len_lines() {
        let start = rope.line_to_char(line).max(scan_from);
        let end = if line + 1 >= rope.len_lines() {
            rope.len_chars()
        } else {
            rope.line_to_char(line + 1)
        }
        .min(to);
        if end.saturating_sub(rope.line_to_char(line)) > RAINBOW_MAX_LINE {
            line += 1;
            continue;
        }
        let line_byte = rope.line_to_byte(line);
        for (k, ch) in rope
            .chars_at(start)
            .take(end.saturating_sub(start))
            .enumerate()
        {
            let i = start + k;
            while s < skip.len() && skip[s].end <= i {
                s += 1;
            }
            if skip.get(s).is_some_and(|r| r.start <= i) {
                continue;
            }
            let level = match ch {
                '(' | '[' | '{' => {
                    depth += 1;
                    Some(depth - 1)
                }
                ')' | ']' | '}' => {
                    depth = depth.saturating_sub(1);
                    Some(depth)
                }
                _ => None,
            };
            if let Some(level) = level
                && i >= from
            {
                let at = rope.char_to_byte(i) - line_byte;
                out.push((line, at..at + 1, colours[level % RAINBOW_COLOURS]));
            }
        }
        line += 1;
    }
    out
}

impl DecoCache {
    /// Forget colours: the syntax worker published new highlights.
    pub fn invalidate(&mut self) {
        self.blocks.clear();
    }
}

#[allow(missing_debug_implementations)] // borrows the whole core
pub struct CoreSource<'a> {
    pub ide: &'a Ide,
    pub id: DocumentId,
    pub cache: &'a RefCell<DecoCache>,
}

fn line_break_len(text: &Document, line: usize) -> usize {
    let Some(l) = text.line(line) else {
        return 0;
    };
    let n = l.len_chars();
    if n == 0 {
        return 0;
    }
    match l.char(n - 1) {
        '\n' if n >= 2 && l.char(n - 2) == '\r' => 2,
        '\n' | '\r' | '\u{b}' | '\u{c}' => 1,
        '\u{85}' => 2,
        '\u{2028}' | '\u{2029}' => 3,
        _ => 0,
    }
}

pub fn line_len(text: &Document, line: usize) -> usize {
    text.line(line)
        .map_or(0, |l| l.len_bytes() - line_break_len(text, line))
}

pub fn pos_to_char(text: &Document, pos: Pos) -> usize {
    let rope = text.rope();
    let line = pos.line.min(rope.len_lines().saturating_sub(1));
    let byte = rope.line_to_byte(line) + pos.byte.min(line_len(text, line));
    rope.byte_to_char(byte.min(rope.len_bytes()))
}

pub fn char_to_pos(text: &Document, ch: usize) -> Pos {
    let rope = text.rope();
    let ch = ch.min(rope.len_chars());
    let line = rope.char_to_line(ch);
    let byte = rope.char_to_byte(ch) - rope.line_to_byte(line);
    Pos::new(line, byte.min(line_len(text, line)))
}

impl CoreSource<'_> {
    fn text(&self) -> Option<&Document> {
        self.ide.document(self.id).map(|d| &d.text)
    }

    fn block(&self, block: usize) -> Rc<Vec<(usize, Range<usize>, Rgba)>> {
        let mut cache = self.cache.borrow_mut();
        let rev = self.revision();
        if cache.rev != rev {
            cache.rev = rev;
            cache.blocks.clear();
        }
        if let Some(b) = cache.blocks.get(&block) {
            return b.clone();
        }
        let mut out = Vec::new();
        if let Some(text) = self.text() {
            let rope = text.rope();
            let lines = block * BLOCK..((block + 1) * BLOCK).min(rope.len_lines());
            for (range, class) in self.ide.syntax_spans(self.id, lines.clone()) {
                let color = cache
                    .palette
                    .as_ref()
                    .and_then(|p| p.get(&class).copied())
                    .unwrap_or_else(|| color_of(class));
                let (a, b) = (rope.char_to_byte(range.start), rope.char_to_byte(range.end));
                let first = rope.byte_to_line(a);
                let last = rope.byte_to_line(b.max(a + 1) - 1).max(first);
                for line in first..=last {
                    let lb = rope.line_to_byte(line);
                    let len = line_len(text, line);
                    let s = a.saturating_sub(lb).min(len);
                    let e = (b - lb.min(b)).min(len);
                    if s < e {
                        out.push((line, s..e, color));
                    }
                }
            }
            if let Some(colours) = &cache.rainbow {
                out.extend(rainbow_spans(self.ide, self.id, lines.clone(), colours));
            }
            // Keep a bounded number of blocks: a screen or two of each view.
            if cache.blocks.len() > 32 {
                cache.blocks.clear();
            }
        }
        let out = Rc::new(out);
        cache.blocks.insert(block, out.clone());
        out
    }
}

impl Source for CoreSource<'_> {
    fn revision(&self) -> u64 {
        self.text().map_or(0, |t| t.revision().0)
    }

    fn len_lines(&self) -> usize {
        self.text().map_or(1, Document::len_lines)
    }

    fn line_len(&self, line: usize) -> usize {
        self.text().map_or(0, |t| line_len(t, line))
    }

    fn line_break(&self, line: usize) -> &'static str {
        let Some(text) = self.text() else {
            return "";
        };
        let Some(l) = text.line(line) else {
            return "";
        };
        let n = l.len_chars();
        match (
            n.checked_sub(2).map(|i| l.char(i)),
            n.checked_sub(1).map(|i| l.char(i)),
        ) {
            (Some('\r'), Some('\n')) => "\r\n",
            (_, Some('\n')) => "\n",
            (_, Some('\r')) => "\r",
            (_, Some('\u{b}')) => "\u{b}",
            (_, Some('\u{c}')) => "\u{c}",
            (_, Some('\u{85}')) => "\u{85}",
            (_, Some('\u{2028}')) => "\u{2028}",
            (_, Some('\u{2029}')) => "\u{2029}",
            _ => "",
        }
    }

    fn floor_boundary(&self, line: usize, byte: usize) -> usize {
        let Some(text) = self.text() else {
            return 0;
        };
        let rope = text.rope();
        let lb = rope.line_to_byte(line);
        let at = lb + byte.min(line_len(text, line));
        rope.char_to_byte(rope.byte_to_char(at)) - lb
    }

    fn read(&self, line: usize, range: Range<usize>, out: &mut String) {
        if let Some(text) = self.text() {
            let rope = text.rope();
            let lb = rope.line_to_byte(line);
            for chunk in rope.byte_slice(lb + range.start..lb + range.end).chunks() {
                out.push_str(chunk);
            }
        }
    }

    fn scan(&self, line: usize, range: Range<usize>, f: &mut dyn FnMut(usize, &str) -> bool) {
        // The rope lends its chunks: nothing is copied.
        if let Some(text) = self.text() {
            let rope = text.rope();
            let lb = rope.line_to_byte(line);
            let mut at = range.start;
            for chunk in rope.byte_slice(lb + range.start..lb + range.end).chunks() {
                if !f(at, chunk) {
                    return;
                }
                at += chunk.len();
            }
        }
    }

    fn decorate(&self, line: usize, range: Range<usize>, out: &mut LineDeco) {
        for (l, r, color) in self.block(line / BLOCK).iter() {
            if *l == line && r.start < range.end && r.end > range.start {
                out.spans.push((r.clone(), *color));
            }
        }
        let Some(doc) = self.ide.document(self.id) else {
            return;
        };
        if !doc.diagnostics.is_empty() && !self.cache.borrow().skip_diagnostics {
            let rope = doc.text.rope();
            let (start, len) = (rope.line_to_char(line), line_len(&doc.text, line));
            let end = start + doc.text.line(line).map_or(0, |l| l.len_chars());
            let lb = rope.line_to_byte(line);
            for d in &doc.diagnostics {
                if d.range.start < end && d.range.end.max(d.range.start + 1) > start {
                    // The theme's roles, as the core's decorations use.
                    let theme = &self.ide.theme().editor;
                    let color = match d.severity {
                        Severity::Error => theme.error.0,
                        Severity::Warning => theme.warning.0,
                        Severity::Information => theme.info.0,
                        Severity::Hint => theme.gutter_foreground.0,
                    };
                    let a = rope.char_to_byte(d.range.start.max(start)) - lb;
                    let b = rope.char_to_byte(d.range.end.min(end)) - lb;
                    out.underlines
                        .push((a.min(len)..b.min(len).max(a.min(len)), color));
                }
            }
        }
        if let Some(inlays) = self.cache.borrow().inlays.get(&line) {
            out.inlays.extend(
                inlays
                    .iter()
                    .filter(|i| i.at >= range.start && i.at <= range.end)
                    .cloned(),
            );
        }
    }
}

fn core_sels(ide: &Ide, id: DocumentId) -> Vec<Sel> {
    let Some(doc) = ide.document(id) else {
        return vec![Sel::default()];
    };
    std::iter::once(&doc.selection)
        .chain(&doc.secondary_selections)
        .map(|s| {
            Sel::new(
                char_to_pos(&doc.text, s.anchor),
                char_to_pos(&doc.text, s.head),
            )
        })
        .collect()
}

/// Selections of record as a comparable value: the revision and every
/// selection as char offsets. A host compares it frame to frame to see
/// whether something other than the view moved the selections.
pub fn selection_state(ide: &Ide, id: DocumentId) -> Option<(u64, Vec<(usize, usize)>)> {
    let doc = ide.document(id)?;
    Some((
        doc.revision().0,
        std::iter::once(&doc.selection)
            .chain(&doc.secondary_selections)
            .map(|s| (s.anchor, s.head))
            .collect(),
    ))
}

/// Make the view's selections the selections of record, without an edit:
/// after the view moved or selected. One selection goes through the core's
/// own call (which also ends the undo step and tells language features the
/// caret moved); several go as a replica update without changes.
pub fn push_selections(ide: &mut Ide, id: DocumentId, view: &View) {
    let Some(doc) = ide.document(id) else {
        return;
    };
    let sels = view.selections();
    if core_sels(ide, id)
        .iter()
        .map(|s| (s.anchor, s.head))
        .eq(sels.iter().map(|s| (s.anchor, s.head)))
    {
        return;
    }
    let text = &doc.text;
    if sels.len() == 1 {
        let primary = to_selection(text, &sels[0]);
        ide.set_selection(id, primary);
        return;
    }
    let utf16 = |p: Pos| text.char_to_utf16_offset(pos_to_char(text, p));
    let all: Vec<(usize, usize)> = sels
        .iter()
        .map(|s| (utf16(s.anchor), utf16(s.head)))
        .collect();
    let update = ReplicaUpdate {
        changes: Vec::new(),
        hint: EditGroupHint::Standalone,
        seal_before: true,
        selection: Some(all[0]),
        secondary: Some(all[1..].to_vec()),
    };
    let base = doc.revision();
    if let Err(err) = ide.sync_replica(id, base, None, vec![update], ReplicaLimits::default()) {
        eprintln!("selections refused by the core: {err}");
    }
}

/// Give the view the selections of record.
pub fn pull_selections(ide: &Ide, id: DocumentId, view: &mut View) {
    view.set_selections(core_sels(ide, id));
}

/// Select char ranges `(anchor, head)` in the view, primary first, and
/// make them the selections of record (snippet stops).
pub fn select_chars(ide: &mut Ide, id: DocumentId, view: &mut View, sels: &[(usize, usize)]) {
    let Some(doc) = ide.document(id) else {
        return;
    };
    if sels.is_empty() {
        return;
    }
    let t = &doc.text;
    let len = t.len_chars();
    let at = |c: usize| char_to_pos(t, c.min(len));
    view.set_selections(sels.iter().map(|&(a, h)| Sel::new(at(a), at(h))).collect());
    push_selections(ide, id, view);
}

fn to_selection(text: &Document, s: &Sel) -> Selection {
    Selection {
        anchor: pos_to_char(text, s.anchor),
        head: pos_to_char(text, s.head),
    }
}

/// Selections of a view as UTF-16 offsets, to carry them across an edit
/// made through another view of the same document.
pub fn sel_offsets(ide: &Ide, id: DocumentId, view: &View) -> Vec<(usize, usize)> {
    let Some(doc) = ide.document(id) else {
        return Vec::new();
    };
    let t = &doc.text;
    view.selections()
        .iter()
        .map(|s| {
            (
                t.char_to_utf16_offset(pos_to_char(t, s.anchor)),
                t.char_to_utf16_offset(pos_to_char(t, s.head)),
            )
        })
        .collect()
}

/// Move offsets taken at revision `base` through everything the core
/// applied since, using the core's replica feed, and give them to `view`.
pub fn rebase_selections(
    ide: &mut Ide,
    id: DocumentId,
    base: u64,
    mut offsets: Vec<(usize, usize)>,
    view: &mut View,
) {
    let base = ide_core::text::Revision(base);
    match ide.sync_replica(id, base, None, Vec::new(), ReplicaLimits::default()) {
        Ok(SyncOutcome::Behind { changes, .. }) => {
            for c in &changes {
                let grow = c.insert.encode_utf16().count();
                let map = |o: usize| {
                    if o <= c.from_utf16 {
                        o
                    } else if o >= c.to_utf16 {
                        o - (c.to_utf16 - c.from_utf16) + grow
                    } else {
                        c.from_utf16 + grow
                    }
                };
                for o in &mut offsets {
                    *o = (map(o.0), map(o.1));
                }
            }
        }
        Ok(SyncOutcome::Applied(_)) => {}
        // The feed no longer reaches back: keep what is still inside the text.
        _ => {}
    }
    let Some(doc) = ide.document(id) else {
        return;
    };
    let t = &doc.text;
    let at = |o: usize| {
        let o = o.min(t.len_utf16());
        // An offset inside a surrogate pair cannot happen for offsets the
        // core produced; fall back to the end of the text.
        char_to_pos(
            t,
            t.checked_utf16_offset_to_char(o).unwrap_or(t.len_chars()),
        )
    };
    let before = affinity_of(view);
    view.set_selections(offsets.iter().map(|o| Sel::new(at(o.0), at(o.1))).collect());
    // The same carets, carried through the edit: each keeps its affinity.
    view.set_affinity(&before);
}

/// Carry UTF-16 `(start, end)` ranges taken at revision `base` to the
/// current text through the core's change feed. A start keeps to the left
/// of text inserted at it and an end takes it, so a range grows with text
/// typed at its end; a range inside a replaced stretch collapses to it.
/// `false` when the feed no longer reaches back to `base` (the caller
/// drops what it carried).
pub fn map_offsets(
    ide: &mut Ide,
    id: DocumentId,
    base: u64,
    offsets: &mut [(usize, usize)],
) -> bool {
    if ide.document(id).map(|d| d.revision().0) == Some(base) {
        return true;
    }
    match ide.sync_replica(
        id,
        ide_core::text::Revision(base),
        None,
        Vec::new(),
        ReplicaLimits::default(),
    ) {
        Ok(SyncOutcome::Behind { changes, .. }) => {
            for c in &changes {
                let grow = c.insert.encode_utf16().count();
                let shift = |o: usize| o - (c.to_utf16 - c.from_utf16) + grow;
                for (a, b) in offsets.iter_mut() {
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
            true
        }
        Ok(SyncOutcome::Applied(_)) => true,
        _ => false,
    }
}

/// The char offset of a UTF-16 offset the core produced (clamped to the
/// text).
pub fn utf16_to_char(text: &Document, o: usize) -> usize {
    text.checked_utf16_offset_to_char(o.min(text.len_utf16()))
        .unwrap_or(text.len_chars())
}

/// Selection sets remembered for their caret affinity.
pub const AFFINITY_MEMORY: usize = 32;

/// Caret affinity across changes the core makes (undo, redo, edits from
/// elsewhere). The core keeps every selection's position but not which
/// side of a wrap or a direction border the caret sits on ([`Sel::upstream`]);
/// a view remembers it here. Undo and redo restore a selection set the
/// view had before, so a set seen again gets its affinity back; an edit
/// made elsewhere keeps each caret's affinity as the core carries the
/// carets along.
#[derive(Debug, Default)]
pub struct Affinity {
    /// Document length (chars), selections as char `(anchor, head)` and
    /// their affinity; only sets with an upstream caret, newest last.
    seen: std::collections::VecDeque<Seen>,
}

/// Document length, selections as char `(anchor, head)`, affinity.
type Seen = (usize, Vec<(usize, usize)>, Vec<bool>);

impl Affinity {
    fn key(ide: &Ide, id: DocumentId, view: &View) -> Option<(usize, Vec<(usize, usize)>)> {
        let t = &ide.document(id)?.text;
        let sels = view
            .selections()
            .iter()
            .map(|s| (pos_to_char(t, s.anchor), pos_to_char(t, s.head)))
            .collect();
        Some((t.len_chars(), sels))
    }

    /// Remember the view's affinity for its current selections.
    pub fn note(&mut self, ide: &Ide, id: DocumentId, view: &View) {
        let flags: Vec<bool> = view.selections().iter().map(|s| s.upstream).collect();
        if !flags.iter().any(|u| *u) {
            return;
        }
        let Some((len, sels)) = Self::key(ide, id, view) else {
            return;
        };
        if self
            .seen
            .back()
            .is_some_and(|(l, s, f)| *l == len && *s == sels && *f == flags)
        {
            return;
        }
        self.seen.retain(|(l, s, _)| !(*l == len && *s == sels));
        if self.seen.len() == AFFINITY_MEMORY {
            self.seen.pop_front();
        }
        self.seen.push_back((len, sels, flags));
    }

    /// The view took selections from the core; `before` is the affinity
    /// it had. A set seen before gets its affinity back; otherwise, when
    /// the core carried the same carets through an edit (`carried`), each
    /// keeps its own.
    pub fn restore(
        &self,
        ide: &Ide,
        id: DocumentId,
        view: &mut View,
        before: &[bool],
        carried: bool,
    ) {
        let Some((len, sels)) = Self::key(ide, id, view) else {
            return;
        };
        if let Some((_, _, flags)) = self
            .seen
            .iter()
            .rev()
            .find(|(l, s, _)| *l == len && *s == sels)
        {
            let flags = flags.clone();
            view.set_affinity(&flags);
        } else if carried && before.len() == view.selections().len() {
            view.set_affinity(before);
        }
    }
}

/// Each selection's affinity, in order.
pub fn affinity_of(view: &View) -> Vec<bool> {
    view.selections().iter().map(|s| s.upstream).collect()
}

/// [`apply`] for a document that other views show too: their selections
/// are carried through the edit.
pub fn apply_shared(
    ide: &mut Ide,
    id: DocumentId,
    view: &mut View,
    intent: Intent,
    others: &mut [&mut View],
) -> bool {
    let Some(base) = ide.document(id).map(|d| d.revision().0) else {
        return false;
    };
    let offsets: Vec<_> = others.iter().map(|v| sel_offsets(ide, id, v)).collect();
    let changed = apply(ide, id, view, intent);
    if changed {
        for (other, offsets) in others.iter_mut().zip(offsets) {
            rebase_selections(ide, id, base, offsets, other);
        }
    }
    changed
}

/// Apply what the user asked for to the core, as one transaction, and take
/// the resulting selections back. Returns whether the text changed.
pub fn apply(ide: &mut Ide, id: DocumentId, view: &mut View, intent: Intent) -> bool {
    let Some(doc) = ide.document(id) else {
        return false;
    };
    let before = doc.revision();
    let text = &doc.text;
    let moved = core_sels(ide, id)
        .iter()
        .map(|s| (s.anchor, s.head))
        .ne(view.selections().iter().map(|s| (s.anchor, s.head)));
    match intent {
        Intent::Drop { changes, select } => {
            let mut update = replica_update(text, &changes, view.selections()[0], true);
            // The dropped text is selected; one undo step.
            update.hint = EditGroupHint::Standalone;
            update.secondary = None;
            update.selection = Some(inserted_range(text, &changes, select));
            if let Err(err) =
                ide.sync_replica(id, before, None, vec![update], ReplicaLimits::default())
            {
                eprintln!("edit refused by the core: {err}");
            }
        }
        Intent::Replace {
            changes,
            selections,
        } => {
            let mut update = replica_update(text, &changes, view.selections()[0], true);
            update.hint = EditGroupHint::Standalone;
            let after = selections_after(text, &changes, &selections);
            update.selection = after.first().copied();
            update.secondary = (after.len() > 1).then(|| after[1..].to_vec());
            if let Err(err) =
                ide.sync_replica(id, before, None, vec![update], ReplicaLimits::default())
            {
                eprintln!("edit refused by the core: {err}");
            }
        }
        Intent::Changes(changes) => {
            let update = replica_update(text, &changes, view.selections()[0], moved);
            if let Err(err) =
                ide.sync_replica(id, before, None, vec![update], ReplicaLimits::default())
            {
                eprintln!("edit refused by the core: {err}");
            }
        }
        other => {
            if moved {
                // Every caret: the core types at each one (NF-R12).
                let sels = view.selections();
                let primary = to_selection(text, &sels[0]);
                let secondary = sels[1..].iter().map(|s| to_selection(text, s)).collect();
                ide.set_selections(id, SelectionSet::new(primary, secondary));
            }
            match other {
                Intent::Type(t) => ide.edit(id, EditCommand::Type(t)),
                Intent::Paste(t) => ide.edit(id, EditCommand::Insert(t)),
                Intent::Newline => ide.edit(id, EditCommand::Newline),
                Intent::Backspace => ide.edit(id, EditCommand::Backspace),
                Intent::Delete => ide.edit(id, EditCommand::DeleteForward),
                Intent::DeleteWordBack => ide.edit(id, EditCommand::DeleteWordBackward),
                Intent::Indent => ide.edit(id, EditCommand::Indent),
                Intent::Undo => ide.undo(id),
                Intent::Redo => ide.redo(id),
                Intent::Changes(_) | Intent::Drop { .. } | Intent::Replace { .. } => {
                    unreachable!()
                }
            }
        }
    }
    pull_selections(ide, id, view);
    ide.document(id).is_some_and(|d| d.revision() != before)
}

/// `selections` (positions in the text after `changes`) as UTF-16
/// `(anchor, head)` pairs of that text. The text after is a copy of the
/// rope (shared nodes, so cheap) with the changes applied.
fn selections_after(
    text: &Document,
    changes: &[Change],
    selections: &[Sel],
) -> Vec<(usize, usize)> {
    let mut rope = text.rope().clone();
    for c in changes.iter().rev() {
        let (a, b) = (pos_to_char(text, c.start), pos_to_char(text, c.end));
        rope.remove(a..b);
        rope.insert(a, &c.text);
    }
    let at = |p: Pos| {
        let line = p.line.min(rope.len_lines().saturating_sub(1));
        let slice = rope.line(line);
        let content = slice
            .chars()
            .take_while(|c| {
                !matches!(
                    c,
                    '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}'
                )
            })
            .map(char::len_utf8)
            .sum::<usize>();
        let byte = rope.line_to_byte(line) + p.byte.min(content);
        rope.char_to_utf16_cu(rope.byte_to_char(byte))
    };
    selections
        .iter()
        .map(|s| (at(s.anchor), at(s.head)))
        .collect()
}

/// Where the text inserted by `changes[select]` lies after all of them, as
/// a UTF-16 `(anchor, head)`.
fn inserted_range(text: &Document, changes: &[Change], select: usize) -> (usize, usize) {
    let utf16 = |p: Pos| text.char_to_utf16_offset(pos_to_char(text, p));
    let mut delta: isize = 0;
    for (i, c) in changes.iter().enumerate() {
        let (from, to) = (utf16(c.start), utf16(c.end));
        let grow = c.text.encode_utf16().count();
        let start = (from as isize + delta) as usize;
        if i == select {
            return (start, start + grow);
        }
        delta += grow as isize - (to - from) as isize;
    }
    (0, 0)
}

fn replica_update(
    text: &Document,
    changes: &[Change],
    primary: Sel,
    seal_before: bool,
) -> ReplicaUpdate {
    let utf16 = |p: Pos| text.char_to_utf16_offset(pos_to_char(text, p));
    let mut out = Vec::with_capacity(changes.len());
    let mut carets = Vec::with_capacity(changes.len());
    let mut delta: isize = 0;
    let mut primary_at = 0;
    for (i, c) in changes.iter().enumerate() {
        let (from, to) = (utf16(c.start), utf16(c.end));
        let grow = c.text.encode_utf16().count();
        let caret = (from as isize + delta) as usize + grow;
        delta += grow as isize - (to - from) as isize;
        carets.push((caret, caret));
        if c.start <= primary.head && primary.head <= c.end {
            primary_at = i;
        }
        out.push(ReplicaChange {
            from_utf16: from,
            to_utf16: to,
            insert: c.text.clone(),
        });
    }
    let hint = if changes
        .iter()
        .all(|c| c.start == c.end && c.text.chars().count() == 1)
    {
        EditGroupHint::Typing
    } else if changes.iter().all(|c| c.text.is_empty()) {
        EditGroupHint::Deleting
    } else {
        EditGroupHint::Standalone
    };
    let selection = carets.remove(primary_at);
    ReplicaUpdate {
        changes: out,
        hint,
        seal_before,
        selection: Some(selection),
        secondary: Some(carets),
    }
}
