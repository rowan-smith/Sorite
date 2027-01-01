//! One view of a document: scroll position, selections, input and painting.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use unicode_bidi::BidiDataSource as _;

use unicode_segmentation::UnicodeSegmentation;

use crate::layout::{Context, Laid, Shared};
use crate::{
    Change, Clip, Inlay, Intent, LineDeco, LineMarks, MarkShape, Pos, Quad, Rect, Scene, Sel,
    Source,
};

/// Lines longer than this are laid out in pieces of `PIECE` bytes, and only
/// the pieces in the viewport are read from the document.
const LONG: usize = 4096;
const PIECE: usize = 2048;
/// Bytes of the line on either side of a piece that it is shaped with, so
/// that no border changes a glyph: joining forms, ligatures and kerning
/// across it come out as in the unbroken line. A font whose contextual
/// rules reach further than this across a border is the stated limit.
const CONTEXT: usize = 32;
/// An isolate whose direction is decided by its first strong character
/// (U+2068) is looked into this far; past it, it counts as left to right.
const FSI_LOOKAHEAD: usize = 65_536;
/// Embeddings and isolates deeper than this are ignored, as UAX #9 does.
const MAX_DEPTH: usize = 125;
/// Border places are judged in fixed blocks of this many bytes, with this
/// many bytes on either side to resolve direction levels.
const BLOCK: usize = 256;
const BLOCK_MARGIN: usize = 64;
/// The longest run above the paragraph's level that is kept in one piece
/// of an unwrapped long line (see `View::choose_border`).
const MAX_RUN: usize = 16_384;
/// The longest grapheme cluster that caret movement and deletion treat as
/// one; a longer one (only built on purpose) is split there.
const MAX_CLUSTER: usize = 65_536;
/// Most characters standing in for the rest of a long line after a piece.
const MAX_SUFFIX: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    Up,
    Down,
    WordLeft,
    WordRight,
    LineStart,
    LineEnd,
    DocStart,
    DocEnd,
    PageUp,
    PageDown,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Text(String),
    Paste(String),
    Newline,
    Backspace,
    Delete,
    DeleteWordBack,
    Tab,
    Undo,
    Redo,
    Move(Motion, bool),
    /// Pointer press at view pixels. `extend` is shift, `add` adds a caret.
    Press {
        x: f32,
        y: f32,
        extend: bool,
        add: bool,
        clicks: u8,
    },
    Drag {
        x: f32,
        y: f32,
    },
    /// The pointer was released. Ends a drag of selected text: the text
    /// moves to where it was dropped, or is copied there with `copy`.
    Release {
        copy: bool,
    },
    SelectAll,
    /// Add a caret on the next (`true`) or previous visible line.
    AddCaret(bool),
    /// Back to one caret.
    Collapse,
    Scroll {
        dx: f32,
        dy: f32,
    },
    /// IME pre-edit text; empty ends composition without a commit.
    Preedit(String),
    Commit(String),
    AcceptGhost,
    /// Move, copy or delete the lines of every selection.
    Lines(crate::LineOp),
    /// Toggle line or block comments with the language's tokens.
    Comment(crate::CommentKind, crate::CommentTokens),
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PaintStats {
    pub lines: usize,
    pub pieces: usize,
    pub glyphs: usize,
    pub built: u64,
    pub hits: u64,
}

/// A text run for assistive technology: part of one document line, whose
/// characters are the document's grapheme clusters (a cluster longer than
/// 255 bytes counts as several characters).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct A11yLine {
    pub line: usize,
    /// Document byte of the line where the run starts; with `line`, the
    /// run's identity.
    pub start: usize,
    pub y: f32,
    pub height: f32,
    pub text: String,
    pub char_lengths: Vec<u8>,
    /// Left edges and advances in view pixels from the text origin, for
    /// runs on screen; empty otherwise.
    pub char_positions: Vec<f32>,
    pub char_widths: Vec<f32>,
    pub word_starts: Vec<u8>,
    pub rtl: bool,
    /// Whether the line is on screen.
    pub visible: bool,
    /// The last run of its line: the line break follows it.
    pub ends_line: bool,
    /// The whole line is in the tree.
    pub complete: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct A11yTree {
    /// In document order.
    pub runs: Vec<A11yLine>,
    /// Selection ends as (index into `runs`, character index), when the
    /// end is in the tree.
    pub anchor: Option<(usize, usize)>,
    pub focus: Option<(usize, usize)>,
    pub x: f32,
    /// The whole document is in the tree.
    pub whole: bool,
}

/// Characters in a run at most: AccessKit counts word starts in a byte.
pub const A11Y_RUN_CHARS: usize = 250;
/// Alignment of the window into a caret line too long to expose whole.
pub const A11Y_BLOCK: usize = 64 * 1024;

/// How much text assistive technology gets ([`View::a11y_tree`]).
#[derive(Debug, Clone)]
pub struct A11yLimits {
    /// Lines either side of the caret, when the document is not whole.
    pub margin: usize,
    /// A document of at most this many lines and `whole_bytes` bytes is
    /// exposed whole.
    pub whole_lines: usize,
    pub whole_bytes: usize,
    /// The caret's line is exposed whole up to this; beyond, a window of
    /// this size around the caret.
    pub caret_line_bytes: usize,
    /// Other lines of a windowed document: their first bytes.
    pub line_bytes: usize,
}

impl Default for A11yLimits {
    /// Sized so that building the description costs a few milliseconds a
    /// frame while assistive technology is connected (release build, VM:
    /// 4,999 lines of 48 bytes about 4 ms; the `a11y_cost` example).
    fn default() -> Self {
        Self {
            margin: 200,
            whole_lines: 5_000,
            whole_bytes: 256 * 1024,
            caret_line_bytes: 64 * 1024,
            line_bytes: 4096,
        }
    }
}

/// Cut `text` (document bytes from `lo` of a line) into runs of at most
/// [`A11Y_RUN_CHARS`] characters: `f(start byte in the line, run)`.
fn cut_runs(text: &str, lo: usize, mut f: impl FnMut(usize, &str)) {
    let mut start = 0;
    let mut count = 0;
    for_chars(text, |at, _, _| {
        if count == A11Y_RUN_CHARS {
            f(lo + start, &text[start..at]);
            start = at;
            count = 0;
        }
        count += 1;
    });
    if start < text.len() {
        f(lo + start, &text[start..]);
    }
}

/// The characters of `text`: grapheme clusters, a cluster longer than 255
/// bytes cut at character boundaries. `f(byte, length, starts a word)`.
fn for_chars(text: &str, mut f: impl FnMut(usize, usize, bool)) {
    use unicode_segmentation::UnicodeSegmentation;
    // 0 white space, 1 word, 2 punctuation: a word starts where the class
    // changes to anything but white space (trailing white space belongs to
    // the word before it).
    let class = |g: &str| match g.chars().next() {
        Some(c) if c.is_whitespace() => 0u8,
        Some(c) if c.is_alphanumeric() || c == '_' => 1,
        _ => 2,
    };
    let mut prev = 0u8;
    if text.is_ascii() {
        // Every ASCII character is a grapheme of its own (line text holds
        // no line break, so no CR LF pair).
        for (at, b) in text.bytes().enumerate() {
            let c = if (b as char).is_whitespace() {
                0u8
            } else if b.is_ascii_alphanumeric() || b == b'_' {
                1
            } else {
                2
            };
            f(at, 1, c != 0 && c != prev);
            prev = c;
        }
        return;
    }
    for (at, g) in text.grapheme_indices(true) {
        let c = class(g);
        let word = c != 0 && c != prev;
        prev = c;
        if g.len() <= 255 {
            f(at, g.len(), word);
            continue;
        }
        let mut from = 0;
        while from < g.len() {
            let mut to = (from + 255).min(g.len());
            while !g.is_char_boundary(to) {
                to -= 1;
            }
            f(at + from, to - from, word && from == 0);
            from = to;
        }
    }
}

/// Character positions of a run from where its line's document bytes are
/// drawn (sorted by byte; each extends to the next). A run gets positions
/// only when all of its characters are drawn.
fn place(run: &mut A11yLine, drawn: &[(usize, f32, f32)], drawn_end: usize) {
    let mut positions = Vec::with_capacity(run.char_lengths.len());
    let mut widths = Vec::with_capacity(run.char_lengths.len());
    let mut at = run.start;
    for len in &run.char_lengths {
        let len = *len as usize;
        let i = drawn.partition_point(|d| d.0 <= at);
        if i == 0 || at >= drawn_end {
            return;
        }
        let (d, x, w) = drawn[i - 1];
        let end = drawn.get(i).map_or(drawn_end.max(d + 1), |n| n.0);
        // A character inside a cluster gets its share of the advance.
        let span = (end - d).max(1) as f32;
        let share = (len.min(end.saturating_sub(at)).max(1)) as f32 / span;
        positions.push(x + w * (at - d) as f32 / span);
        widths.push(w * share);
        at += len;
    }
    run.char_positions = positions;
    run.char_widths = widths;
}

#[derive(Debug, Clone, Copy)]
struct Slot {
    line: usize,
    y: f32,
    h: f32,
}

/// Places a border may go in a block of a long line: byte, at the
/// paragraph's level, after white space.
type Places = Rc<Vec<(usize, bool, bool)>>;

/// Selected text being dragged within the editor.
#[derive(Debug, Clone, Copy)]
struct TextDrag {
    from: Pos,
    to: Pos,
    /// Where the press was: a release without a move puts the caret here.
    press: Pos,
    drop: Option<Pos>,
}

pub struct View {
    width: f32,
    height: f32,
    wrap: bool,
    top: usize,
    top_px: f32,
    scroll_x: f32,
    /// Sticky scroll on, and the header lines pinned in the last frame
    /// with the height they cover.
    sticky: bool,
    sticky_lines: Vec<usize>,
    sticky_h: f32,
    /// An Alt+press that a drag turns into a column (rectangular)
    /// selection: its line and text x.
    column: Option<(usize, f32)>,
    sels: Vec<Sel>,
    goal_x: Option<f32>,
    /// Hidden line ranges, ascending and disjoint. The line before a range
    /// shows the fold marker.
    folds: Vec<Range<usize>>,
    ghost: Option<String>,
    preedit: Option<String>,
    /// A press inside the selection starts a drag of its text.
    text_drag: Option<TextDrag>,
    slots: Vec<Slot>,
    max_w: f32,
    rev: u64,
    /// The text `rev` belongs to ([`Source::text_id`]).
    text: u64,
    /// Width and rows of pieces of long lines laid out at this revision.
    dims: HashMap<(usize, usize), (f32, u32)>,
    /// Chosen borders between the pieces of long lines, and the direction
    /// of long lines, at this revision.
    borders: HashMap<(usize, usize), usize>,
    /// Per long line at this revision: paragraph direction and direction
    /// state checkpoints (see [`Scan`]).
    info: HashMap<usize, LineInfo>,
    /// Soft wrap: the starts of the pieces of long lines found so far. Each
    /// starts a row, so wrapping runs on across borders.
    chains: HashMap<usize, Vec<usize>>,
    /// Bytes read for a soft-wrapped piece whose first row was longer than
    /// the usual read.
    reads: HashMap<(usize, usize), usize>,
    /// Candidate border places by fixed block of a long line.
    places: HashMap<(usize, usize), Places>,
    long: usize,
    piece: usize,
    /// Soft wrap: where the view's top is inside a long top line, as a
    /// byte of it and a distance from that byte's row. Kept so that rows
    /// measured above it (replacing estimates) do not move what is shown.
    anchor: Option<(usize, usize, f32)>,
    gutter: f32,
    /// Columns at the left of the gutter for marks (breakpoints).
    mark_cols: u8,
    /// Line numbers in the gutter (off for a terminal screen).
    numbers: bool,
    /// Tint the caret's line (off for a terminal screen).
    current_line: bool,
    buf: String,
    deco: LineDeco,
    marks: LineMarks,
    /// Where the last frame drew notes: line, x, y and width.
    notes: Vec<(usize, f32, f32, f32)>,
    pub stats: PaintStats,
}

/// Columns between the end of a line and its note, and the fewest a note
/// is drawn in.
const NOTE_GAP: f32 = 4.0;
const NOTE_LEAST: f32 = 12.0;

impl Default for View {
    fn default() -> Self {
        Self::new()
    }
}

impl View {
    pub fn new() -> Self {
        Self {
            width: 800.0,
            height: 600.0,
            wrap: false,
            top: 0,
            top_px: 0.0,
            scroll_x: 0.0,
            sticky: false,
            sticky_lines: Vec::new(),
            sticky_h: 0.0,
            column: None,
            sels: vec![Sel::default()],
            goal_x: None,
            folds: Vec::new(),
            ghost: None,
            preedit: None,
            text_drag: None,
            slots: Vec::new(),
            max_w: 0.0,
            rev: u64::MAX,
            text: 0,
            dims: HashMap::new(),
            borders: HashMap::new(),
            info: HashMap::new(),
            chains: HashMap::new(),
            reads: HashMap::new(),
            places: HashMap::new(),
            long: LONG,
            piece: PIECE,
            anchor: None,
            gutter: 0.0,
            mark_cols: 0,
            numbers: true,
            current_line: true,
            buf: String::new(),
            deco: LineDeco::default(),
            marks: LineMarks::default(),
            notes: Vec::new(),
            stats: PaintStats::default(),
        }
    }

    /// Tint the line of a single caret (on by default; a terminal's
    /// cursor row is not tinted).
    pub fn set_current_line(&mut self, on: bool) {
        self.current_line = on;
    }

    /// Show line numbers in the gutter (on by default). A terminal
    /// screen has none, and then no gutter unless it has mark columns.
    pub fn set_line_numbers(&mut self, on: bool) {
        if on != self.numbers {
            self.numbers = on;
            self.forget();
        }
    }

    pub fn set_size(&mut self, width: f32, height: f32) {
        if (width, height) != (self.width, self.height) {
            if width != self.width {
                self.forget();
            }
            self.width = width;
            self.height = height;
        }
    }

    pub fn set_wrap(&mut self, wrap: bool) {
        if wrap != self.wrap {
            self.wrap = wrap;
            self.scroll_x = 0.0;
            self.forget();
        }
    }

    /// Lines longer than `long` bytes are laid out in pieces of about
    /// `piece` bytes. For tests that compare pieces with unbroken lines.
    #[doc(hidden)]
    pub fn set_piece_bytes(&mut self, long: usize, piece: usize) {
        self.long = long.max(1);
        self.piece = piece.max(16);
        self.forget();
    }

    /// Drop what was derived from the text, the width or the wrap mode.
    fn forget(&mut self) {
        self.dims.clear();
        self.borders.clear();
        self.info.clear();
        self.chains.clear();
        self.reads.clear();
        self.places.clear();
    }

    pub fn wrap(&self) -> bool {
        self.wrap
    }

    pub fn selections(&self) -> &[Sel] {
        &self.sels
    }

    /// Take the selections of record from the core. The first is primary.
    pub fn set_selections(&mut self, sels: Vec<Sel>) {
        self.sels = if sels.is_empty() {
            vec![Sel::default()]
        } else {
            sels
        };
        self.goal_x = None;
    }

    /// Set each selection's caret affinity ([`Sel::upstream`]), in order,
    /// without moving anything (the core keeps positions, not affinity).
    pub fn set_affinity(&mut self, upstream: &[bool]) {
        for (s, &u) in self.sels.iter_mut().zip(upstream) {
            s.upstream = u;
        }
    }

    pub fn set_folds(&mut self, mut folds: Vec<Range<usize>>) {
        folds.retain(|r| r.start > 0 && r.start < r.end);
        folds.sort_by_key(|r| r.start);
        let mut out: Vec<Range<usize>> = Vec::new();
        for r in folds {
            match out.last_mut() {
                Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
                _ => out.push(r),
            }
        }
        self.folds = out;
        while let Some(r) = self.hidden(self.top) {
            self.top = r.start - 1;
            self.top_px = 0.0;
        }
        let folds = self.folds.clone();
        for s in &mut self.sels {
            for p in [&mut s.anchor, &mut s.head] {
                if let Some(r) = folds.iter().find(|r| r.contains(&p.line)) {
                    *p = Pos::new(r.start - 1, usize::MAX);
                }
            }
        }
    }

    pub fn folds(&self) -> &[Range<usize>] {
        &self.folds
    }

    /// Pin the headers of the scopes enclosing the top line above the
    /// text (sticky scroll).
    pub fn set_sticky(&mut self, on: bool) {
        self.sticky = on;
    }

    /// The header lines pinned by the last frame, outermost first.
    pub fn sticky_lines(&self) -> &[usize] {
        &self.sticky_lines
    }

    /// Fold lines `header + 1..=end` under `header`. Carets inside move to
    /// the end of the header line.
    pub fn fold(&mut self, header: usize, end: usize) {
        if end <= header {
            return;
        }
        let mut folds = self.folds.clone();
        folds.push(header + 1..end + 1);
        self.set_folds(folds);
    }

    /// The fold under `header`, if that line is folded.
    pub fn fold_under(&self, header: usize) -> Option<Range<usize>> {
        self.folds.iter().find(|r| r.start == header + 1).cloned()
    }

    /// Unfold the fold under `line` or hiding it. Returns whether one was.
    pub fn unfold(&mut self, line: usize) -> bool {
        let before = self.folds.len();
        self.folds
            .retain(|r| r.start != line + 1 && !r.contains(&line));
        self.folds.len() != before
    }

    /// Unfold everything.
    pub fn unfold_all(&mut self) {
        self.folds.clear();
    }

    /// Lines of the carets, primary first, each once.
    pub fn caret_lines(&self) -> Vec<usize> {
        let mut out: Vec<usize> = Vec::new();
        for s in &self.sels {
            if !out.contains(&s.head.line) {
                out.push(s.head.line);
            }
        }
        out
    }

    /// Inline completion shown after the primary caret (its first line).
    pub fn set_ghost(&mut self, ghost: Option<String>) {
        self.ghost = ghost.filter(|g| !g.is_empty());
    }

    pub fn ghost(&self) -> Option<&str> {
        self.ghost.as_deref()
    }

    pub fn preedit(&self) -> Option<&str> {
        self.preedit.as_deref()
    }

    /// Reserve `columns` character columns at the left of the gutter for
    /// [`crate::Mark`]s.
    pub fn set_mark_columns(&mut self, columns: u8) {
        self.mark_cols = columns;
    }

    /// The gutter mark column under `x` (view pixels), as marks are
    /// painted: each column one character wide after a quarter-character
    /// margin, and [`crate::EDGE_COLUMN`] for the character after the line
    /// numbers. `None` elsewhere.
    pub fn mark_column_at(&self, sh: &Shared, x: f32) -> Option<u8> {
        if x >= self.gutter - sh.char_w && x < self.gutter {
            return Some(crate::EDGE_COLUMN);
        }
        let col = (x / sh.char_w - 0.25).floor();
        (col >= 0.0 && col < f32::from(self.mark_cols)).then_some(col as u8)
    }

    /// The middle of a mark column, in view pixels.
    pub fn mark_centre(&self, sh: &Shared, column: u8) -> f32 {
        (sh.char_w * (f32::from(column) + 0.75)).round()
    }

    /// Width of the gutter in view pixels, as of the last frame.
    pub fn gutter_width(&self) -> f32 {
        self.gutter
    }

    /// The lines painted by the last frame, each with its top and height
    /// in view pixels (a wrapped line once, with all its rows).
    pub fn painted(&self) -> impl Iterator<Item = (usize, f32, f32)> + '_ {
        self.slots.iter().map(|s| (s.line, s.y, s.h))
    }

    /// The line painted at `y` (view pixels) by the last frame.
    pub fn line_at(&self, y: f32) -> Option<usize> {
        self.slots
            .iter()
            .find(|s| y >= s.y && y < s.y + s.h)
            .map(|s| s.line)
    }

    /// The document position nearest to a point of the view, on the lines
    /// of the last frame (for hover and pointer queries; nothing moves).
    pub fn pos_at(&mut self, sh: &mut Shared, src: &dyn Source, x: f32, y: f32) -> Option<Pos> {
        if self.slots.is_empty() || self.rev != src.revision() {
            return None;
        }
        Some(self.view_to_pos(sh, src, x, y).0)
    }

    /// Where `pos` is drawn, in view pixels (x, top, height), when its line
    /// was painted by the last frame.
    pub fn point_of(
        &mut self,
        sh: &mut Shared,
        src: &dyn Source,
        pos: Pos,
    ) -> Option<(f32, f32, f32)> {
        if self.rev != src.revision() {
            return None;
        }
        let slot = *self.slots.iter().find(|s| s.line == pos.line)?;
        let (x, y, h) = self.caret_xy(sh, src, pos, false);
        Some((
            self.gutter + Self::pad(sh) - self.scroll_x + x,
            slot.y + y,
            h,
        ))
    }

    pub fn top_line(&self) -> usize {
        self.top
    }

    /// Lines painted by the last frame.
    pub fn visible_lines(&self) -> Range<usize> {
        match (self.slots.first(), self.slots.last()) {
            (Some(a), Some(b)) => a.line..b.line + 1,
            _ => self.top..self.top + 1,
        }
    }

    pub fn scroll_to_line(&mut self, line: usize) {
        self.top = line;
        self.top_px = 0.0;
        while let Some(r) = self.hidden(self.top) {
            self.top = r.start - 1;
        }
    }

    fn hidden(&self, line: usize) -> Option<&Range<usize>> {
        self.folds.iter().find(|r| r.contains(&line))
    }

    fn next_vis(&self, line: usize, src: &dyn Source) -> Option<usize> {
        let mut l = line + 1;
        if let Some(r) = self.hidden(l) {
            l = r.end;
        }
        (l < src.len_lines()).then_some(l)
    }

    fn prev_vis(&self, line: usize) -> Option<usize> {
        let mut l = line.checked_sub(1)?;
        if let Some(r) = self.hidden(l) {
            l = r.start - 1;
        }
        Some(l)
    }

    fn pad(sh: &Shared) -> f32 {
        (sh.char_w * 0.75).round()
    }

    fn text_width(&self, sh: &Shared) -> f32 {
        (self.width - self.gutter - Self::pad(sh) * 2.0).max(sh.char_w * 4.0)
    }

    fn wrap_width(&self, sh: &Shared) -> Option<f32> {
        self.wrap.then(|| self.text_width(sh))
    }

    /// Follow the document: forget measurements of an older revision and
    /// keep positions inside the text.
    fn sync(&mut self, sh: &Shared, src: &dyn Source) {
        let rev = src.revision();
        let text = src.text_id();
        if rev != self.rev || text != self.text {
            let kept = if text != 0 && text == self.text {
                src.first_change_since(self.rev)
            } else {
                None
            };
            (self.rev, self.text) = (rev, text);
            let mut info = std::mem::take(&mut self.info);
            self.forget();
            if let Some(to) = kept {
                info.retain(|&line, info| line < to.line || (line == to.line && info.cut(to.byte)));
                self.info = info;
            }
        }
        let lines = src.len_lines().max(1);
        let digits = if self.numbers {
            lines.to_string().len().max(3) as f32 + 2.0
        } else {
            0.0
        };
        let gutter = ((digits + f32::from(self.mark_cols)) * sh.char_w).round();
        if gutter != self.gutter {
            self.gutter = gutter;
            self.forget();
        }
        // Bound what is kept for lines that are no longer looked at.
        if self.info.len() > 256 {
            self.info.clear();
        }
        if self.chains.len() > 256 {
            self.chains.clear();
            self.reads.clear();
            self.dims.clear();
        }
        if self.top >= lines {
            self.top = lines - 1;
            self.top_px = 0.0;
        }
        self.folds.retain(|r| r.end <= lines);
        for s in &mut self.sels {
            for p in [&mut s.anchor, &mut s.head] {
                p.line = p.line.min(lines - 1);
                let len = src.line_len(p.line);
                p.byte = if p.byte >= len {
                    len
                } else {
                    src.floor_boundary(p.line, p.byte)
                };
            }
        }
    }

    fn pieces(&self, src: &dyn Source, line: usize) -> usize {
        let len = src.line_len(line);
        if len <= self.long {
            return 1;
        }
        if !self.wrap {
            return len.div_ceil(self.piece);
        }
        let chain = self.chains.get(&line).map_or(&[0][..], Vec::as_slice);
        let last = *chain.last().unwrap_or(&0);
        chain.len() - 1 + (len - last).div_ceil(self.piece)
    }

    /// Bytes of piece `i` of `n`: known, or the nominal size.
    fn piece_bytes(&self, line: usize, i: usize, n: usize, len: usize) -> usize {
        if self.wrap
            && let Some(chain) = self.chains.get(&line)
        {
            if i + 1 < chain.len() {
                return chain[i + 1] - chain[i];
            }
            let last = *chain.last().unwrap_or(&0);
            let k = i + 1 - chain.len();
            return (len - last).saturating_sub(k * self.piece).min(self.piece);
        }
        if i + 1 == n {
            len - i * self.piece
        } else {
            self.piece
        }
    }

    fn piece_of(&mut self, sh: &mut Shared, src: &dyn Source, line: usize, byte: usize) -> usize {
        let n = self.pieces(src, line);
        if n == 1 {
            return 0;
        }
        if self.wrap {
            // Pieces start where rows start: follow the chain to the byte.
            loop {
                let chain = self.chains.entry(line).or_insert_with(|| vec![0]);
                let last = *chain.last().unwrap_or(&0);
                if byte < last || last >= src.line_len(line) {
                    // The end of the line is in the last piece.
                    let k = chain.partition_point(|&b| b <= byte).saturating_sub(1);
                    return k.min(chain.len().saturating_sub(2));
                }
                let k = chain.len() - 1;
                self.lay(sh, src, line, k);
            }
        }
        // A border lies near its nominal place, or before it at the start
        // of a long reordered run (with empty pieces in between).
        let mut k = (byte / self.piece).min(n - 1);
        while k > 0 && byte < self.border(sh, src, line, k) {
            k -= 1;
        }
        while k + 1 < n && byte >= self.border(sh, src, line, k + 1) {
            k += 1;
        }
        k
    }

    fn line_info(&mut self, src: &dyn Source, line: usize) -> &mut LineInfo {
        self.info.entry(line).or_insert_with(|| {
            let (rtl, rtl_from) = paragraph_rtl(src, line);
            LineInfo {
                rtl,
                rtl_from,
                first_script: None,
                marks: vec![(0, Scan::new(rtl))],
            }
        })
    }

    /// The line's first character with a script of its own (scanned
    /// up to that character, and again only after a change before it).
    fn first_script(&mut self, src: &dyn Source, line: usize) -> Option<char> {
        if let Some((found, _)) = self.line_info(src, line).first_script {
            return found;
        }
        let (mut found, mut from) = (None, usize::MAX);
        src.scan(line, 0..src.line_len(line), &mut |at, text| {
            if let Some((i, c)) = text.char_indices().find(|&(_, c)| has_script(c)) {
                (found, from) = (Some(c), at + i + c.len_utf8());
            }
            found.is_none()
        });
        self.line_info(src, line).first_script = Some((found, from));
        found
    }

    /// Whether a long line runs right to left: the Unicode paragraph rule
    /// (its first strong character outside isolates) over the whole line,
    /// found by a scan that stops at that character.
    fn line_rtl(&mut self, src: &dyn Source, line: usize) -> bool {
        self.line_info(src, line).rtl
    }

    /// Direction state and tab column at `byte` of a long line. Kept every
    /// piece's length, so each scan is at most a piece long once the line
    /// has been scanned up to there.
    fn scan_to(&mut self, src: &dyn Source, line: usize, byte: usize) -> Scan {
        let piece = self.piece;
        let tab = 4;
        let info = self.line_info(src, line);
        let i = info
            .marks
            .partition_point(|m| m.0 <= byte)
            .saturating_sub(1);
        let (mut at, mut scan) = info.marks[i].clone();
        let extend = i + 1 == info.marks.len();
        while at < byte {
            let next = if extend {
                src.floor_boundary(line, (at + piece).min(byte).max(at + 1))
            } else {
                byte
            };
            let next = if next <= at { byte } else { next };
            src.scan(line, at..next, &mut |_, text| {
                scan.advance(text, tab);
                true
            });
            resolve_fsi(src, line, next, &mut scan);
            at = next;
            if extend && at < byte {
                self.line_info(src, line).marks.push((at, scan.clone()));
            }
        }
        scan
    }

    /// Start of piece `k` of a long line.
    fn border(&mut self, sh: &mut Shared, src: &dyn Source, line: usize, k: usize) -> usize {
        let len = src.line_len(line);
        let n = self.pieces(src, line);
        if k == 0 || n == 1 {
            return 0;
        }
        if self.wrap {
            loop {
                let chain = self.chains.entry(line).or_insert_with(|| vec![0]);
                if let Some(&b) = chain.get(k) {
                    return b;
                }
                let last = *chain.last().unwrap_or(&0);
                if last >= len {
                    return len;
                }
                let j = chain.len() - 1;
                self.lay(sh, src, line, j);
            }
        }
        if k >= n {
            return len;
        }
        if let Some(&b) = self.borders.get(&(line, k)) {
            return b;
        }
        let b = self.choose_border(src, line, k);
        self.borders.insert((line, k), b);
        b
    }

    /// A border near `k` pieces into the line where the two sides can be
    /// placed apart: a grapheme cluster boundary next to a character at
    /// the paragraph's level, so that no reordered run is split, and
    /// preferably after white space. Shaping across it is exact anyway
    /// (pieces are shaped with context). Borders are chosen independently
    /// of each other, within 192 bytes (a quarter of a small piece) of
    /// their nominal place.
    /// Inside a longer run above the paragraph's level the border moves
    /// back to the start of that run (pieces before it are then empty), so
    /// the run is laid out whole; a run longer than [`MAX_RUN`] is cut,
    /// which is the stated limit.
    fn choose_border(&mut self, src: &dyn Source, line: usize, k: usize) -> usize {
        let len = src.line_len(line);
        let reach = (self.piece / 4).clamp(4, 192);
        let nominal = src.floor_boundary(line, k * self.piece);
        let (lo, hi) = (nominal.saturating_sub(reach), (nominal + reach).min(len));
        let mut best: Option<((bool, bool), usize, usize)> = None;
        for c in self.places(src, line, lo, hi) {
            let key = (c.1, c.2);
            let dist = c.0.abs_diff(nominal);
            if best.is_none_or(|(bk, bd, _)| key > bk || (key == bk && dist < bd)) {
                best = Some((key, dist, c.0));
            }
        }
        if let Some(((true, _), _, at)) = best {
            return at;
        }
        // Inside a run above the paragraph's level: its start, the nearest
        // such place before the nominal one, so that borders stay in order.
        let floor = nominal.saturating_sub(MAX_RUN);
        let mut hi = lo;
        while hi > floor {
            let lo = hi.saturating_sub(BLOCK * 4).max(floor);
            if let Some(c) = self
                .places(src, line, lo, hi)
                .into_iter()
                .rev()
                .find(|c| c.1)
            {
                return c.0;
            }
            hi = lo;
        }
        if floor == 0 {
            // No place at the paragraph's level back to the line start: the
            // run starts the line, which is its start.
            return 0;
        }
        best.map_or(nominal.max(1).min(len), |b| b.2)
    }

    /// Places for a border in `lo..=hi`, ascending: grapheme cluster
    /// boundaries, whether a side is at the paragraph's level, and whether
    /// white space precedes. Each place is judged within its own fixed
    /// block of the line (levels resolved with [`BLOCK_MARGIN`] bytes on
    /// either side), so every border sees the same answer for it.
    fn places(
        &mut self,
        src: &dyn Source,
        line: usize,
        lo: usize,
        hi: usize,
    ) -> Vec<(usize, bool, bool)> {
        let mut out = Vec::new();
        for block in lo / BLOCK..=hi / BLOCK {
            let places = self.block_places(src, line, block);
            out.extend(places.iter().filter(|c| c.0 >= lo && c.0 <= hi).copied());
        }
        out
    }

    fn block_places(&mut self, src: &dyn Source, line: usize, block: usize) -> Places {
        if let Some(p) = self.places.get(&(line, block)) {
            return p.clone();
        }
        let len = src.line_len(line);
        let start = src.floor_boundary(line, (block * BLOCK).min(len));
        let end = src.floor_boundary(line, ((block + 1) * BLOCK).min(len));
        let from = src.floor_boundary(line, start.saturating_sub(BLOCK_MARGIN));
        let to = src.floor_boundary(line, (end + BLOCK_MARGIN).min(len));
        let rtl = self.line_rtl(src, line);
        let scan = self.scan_to(src, line, from);
        let mut text = scan.prefix(rtl);
        let shift = text.len();
        src.read(line, from..to, &mut text);
        if to < len {
            // What follows decides the levels near the window's end.
            let after = self.scan_to(src, line, to);
            text.push_str(&suffix(src, line, to, &after));
        }
        let levels = unicode_bidi::BidiInfo::new(&text, None).levels;
        let base = levels.first().copied();
        let window = &text[shift..];
        let mut places = Vec::new();
        for (g, _) in window.grapheme_indices(true) {
            let at = from + g;
            if g == 0 || at < start || at >= end || at == 0 || at >= len {
                continue;
            }
            let prev = window[..g].chars().next_back();
            let level = |i: usize| levels.get(shift + i).copied();
            let prev_at = g - prev.map_or(1, char::len_utf8);
            let at_base = level(prev_at) == base || level(g) == base;
            places.push((at, at_base, prev.is_some_and(char::is_whitespace)));
        }
        let places = Rc::new(places);
        if self.places.len() > 4096 {
            self.places.clear();
        }
        self.places.insert((line, block), places.clone());
        places
    }

    fn lay(&mut self, sh: &mut Shared, src: &dyn Source, line: usize, piece: usize) -> Rc<Laid> {
        let len = src.line_len(line);
        let n = self.pieces(src, line);
        let wrap = self.wrap_width(sh);
        let mut ctx = Context::default();
        let (a, b) = if n == 1 {
            (0, len)
        } else if self.wrap {
            // The piece starts a row; it reads half a piece more than it
            // keeps, so that its last kept row is decided by what follows.
            let a = self.border(sh, src, line, piece);
            let read = self
                .reads
                .get(&(line, piece))
                .copied()
                .unwrap_or(self.piece + self.piece / 2);
            let mut b = src.floor_boundary(line, (a + read).min(len));
            if b < len && b > a {
                // Read whole grapheme clusters: the end of a cluster cut in
                // two (an emoji sequence without its last part) shapes
                // wider and can move the piece's row breaks.
                let start = self.grapheme_before(src, Pos::new(line, b));
                b = b.max(self.grapheme_after(src, start).byte);
            }
            if b < len {
                ctx.row_cut = Some(self.piece);
            }
            (a, b)
        } else {
            (
                self.border(sh, src, line, piece),
                self.border(sh, src, line, piece + 1),
            )
        };
        if n > 1 {
            let rtl = self.line_rtl(src, line);
            let from = src.floor_boundary(line, a.saturating_sub(CONTEXT));
            let scan = self.scan_to(src, line, from);
            ctx.prefix = scan.prefix(rtl);
            let carried = match scan.script {
                Some(c) => Some(c),
                None => self.first_script(src, line),
            };
            // With soft wrap and nothing before the piece, the prefix
            // shares the piece's first row and would show: the script is
            // carried after the piece instead, where needed (below).
            let late = self.wrap && from == a;
            if let Some(c) = carried
                && !late
                && (scan.level() as usize) + 1 < MAX_DEPTH
            {
                carry_script(&mut ctx.prefix, c);
            }
            src.read(line, from..a, &mut ctx.before);
            let mut col = scan.clone();
            col.advance(&ctx.before, 4);
            ctx.col = col.col;
            if b < len {
                let to = if self.wrap {
                    b
                } else {
                    let to = src.floor_boundary(line, (b + CONTEXT).min(len));
                    src.read(line, b..to, &mut ctx.after);
                    to
                };
                let state = self.scan_to(src, line, to);
                if late
                    && state.script.is_none()
                    && let Some(c) = carried
                {
                    // The piece has no character with a script of its own:
                    // its text takes the script of the line's first one
                    // (after it), which the stand-ins after it must not
                    // replace. That text is never on a row the piece keeps.
                    ctx.after.extend([LRI, c, PDI]);
                }
                ctx.after.push_str(&suffix(src, line, to, &state));
            }
        }
        self.buf.clear();
        src.read(line, a..b, &mut self.buf);
        self.deco.clear();
        src.decorate(line, a..b, &mut self.deco);
        let head = self.sels[0].head;
        let head_here = head.line == line
            && head.byte >= a
            && (head.byte < b || (head.byte == b && (b == len || ctx.row_cut.is_some())));
        if let Some(p) = &self.preedit {
            // The composition is shown at every caret: a commit inserts it
            // at each of them.
            let here = |at: Pos| {
                at.line == line
                    && at.byte >= a
                    && (at.byte < b || (at.byte == b && (b == len || ctx.row_cut.is_some())))
            };
            for s in self.sels.iter().filter(|s| here(s.head)) {
                self.deco.inlays.push(Inlay {
                    at: s.head.byte,
                    text: p.clone(),
                    color: sh.colors.fg,
                    caret_before: false,
                    underline: true,
                    background: None,
                    swatch: None,
                });
            }
        }
        if head_here
            && self.preedit.is_none()
            && let Some(g) = &self.ghost
            && self.sels.len() == 1
            && self.sels[0].is_empty()
        {
            self.deco.inlays.push(Inlay {
                at: head.byte,
                text: g.lines().next().unwrap_or("").to_owned(),
                color: sh.colors.hint,
                caret_before: true,
                underline: false,
                background: None,
                swatch: None,
            });
        }
        if b == len && self.folds.iter().any(|r| r.start == line + 1) {
            self.deco.inlays.push(Inlay {
                at: len,
                text: " ⋯ ".into(),
                color: sh.colors.hint,
                caret_before: true,
                underline: false,
                background: None,
                swatch: None,
            });
        }
        self.deco.inlays.sort_by_key(|i| i.at);
        let laid = sh.lay_in(a, &self.buf, &self.deco, wrap, &ctx);
        if laid.forced && b < len && b - a < MAX_RUN {
            // Everything read fits on one row: read more to find where the
            // row ends, as the unbroken line does (up to MAX_RUN bytes).
            self.reads.insert((line, piece), 2 * (b - a));
            return self.lay(sh, src, line, piece);
        }
        if n > 1 {
            self.dims.insert((line, piece), (laid.width, laid.rows));
            if self.wrap {
                let chain = self.chains.entry(line).or_insert_with(|| vec![0]);
                if chain.len() == piece + 1 && a < len {
                    let end = a + laid.len;
                    let end = if end > a { end } else { b };
                    chain.push(end);
                }
            }
        }
        laid
    }

    /// Offset and size of every piece of a line: x, y, width, height. Pieces
    /// that were not laid out are estimated from their byte length.
    fn offsets(
        &mut self,
        sh: &mut Shared,
        src: &dyn Source,
        line: usize,
    ) -> Vec<(f32, f32, f32, f32)> {
        let n = self.pieces(src, line);
        let row_h = sh.style.row_h;
        if n == 1 {
            let (w, rows) = if self.wrap {
                let l = self.lay(sh, src, line, 0);
                (l.width, l.rows)
            } else {
                (0.0, 1)
            };
            return vec![(0.0, 0.0, w, rows as f32 * row_h)];
        }
        let len = src.line_len(line);
        let wrap = self.wrap_width(sh);
        let (mut x, mut y) = (0.0, 0.0);
        let mut offs: Vec<(f32, f32, f32, f32)> = (0..n)
            .map(|i| {
                let bytes = self.piece_bytes(line, i, n, len);
                let (w, rows) = self.dims.get(&(line, i)).copied().unwrap_or_else(|| {
                    let w = bytes as f32 * sh.char_w;
                    (w, wrap.map_or(1, |ww| (w / ww).ceil().max(1.0) as u32))
                });
                let h = rows as f32 * row_h;
                let at = (x, y, w, h);
                if wrap.is_some() {
                    y += h;
                } else {
                    x += w;
                }
                at
            })
            .collect();
        if wrap.is_none() && self.line_rtl(src, line) {
            // A right-to-left line starts at its right end: the first piece
            // is the rightmost.
            let total = x;
            for o in &mut offs {
                o.0 = total - o.0 - o.2;
            }
        }
        offs
    }

    fn line_height(&mut self, sh: &mut Shared, src: &dyn Source, line: usize) -> f32 {
        if !self.wrap {
            return sh.style.row_h;
        }
        self.offsets(sh, src, line).iter().map(|o| o.3).sum()
    }

    /// Caret of a position in line coordinates: x, top, height.
    fn caret_xy(
        &mut self,
        sh: &mut Shared,
        src: &dyn Source,
        pos: Pos,
        up: bool,
    ) -> (f32, f32, f32) {
        let (piece, x, y, h) = self.caret_in(sh, src, pos.line, pos.byte, up);
        let (ox, oy) = if self.pieces(src, pos.line) == 1 {
            (0.0, 0.0)
        } else {
            let o = self.offsets(sh, src, pos.line)[piece];
            (o.0, o.1)
        };
        (x + ox, y + oy, h)
    }

    /// The piece that shows the caret at `byte`, and the caret in it. At a
    /// soft-wrapped piece's start, the caret may belong to the end of the
    /// row before (after zero-width text, as in the unbroken line): the
    /// previous piece shows it then.
    fn caret_in(
        &mut self,
        sh: &mut Shared,
        src: &dyn Source,
        line: usize,
        byte: usize,
        up: bool,
    ) -> (usize, f32, f32, f32) {
        let piece = self.piece_of(sh, src, line, byte);
        let laid = self.lay(sh, src, line, piece);
        if self.wrap && piece > 0 && byte == laid.base {
            // The previous piece was laid out with this text after it, as
            // in the unbroken line.
            let prev = self.lay(sh, src, line, piece - 1);
            let (x, y, h) = prev.caret(byte - prev.base, up);
            if y + 0.5 < prev.rows as f32 * sh.style.row_h {
                return (piece - 1, x, y, h);
            }
            // On this piece's first row; the previous piece placed it
            // there, where this one puts it with the context before it.
            let (cx, cy, ch) = laid.caret(0, up);
            return if cy < 0.0 {
                (piece, x, 0.0, h)
            } else {
                (piece, cx, cy, ch)
            };
        }
        let (x, y, h) = laid.caret(byte.saturating_sub(laid.base), up);
        (piece, x, y.max(0.0), h)
    }

    fn piece_at(
        &mut self,
        sh: &mut Shared,
        src: &dyn Source,
        line: usize,
        x: f32,
        y: f32,
    ) -> (usize, f32, f32) {
        let offs = self.offsets(sh, src, line);
        let i = if offs.len() == 1 {
            0
        } else if self.wrap {
            offs.iter()
                .position(|o| y < o.1 + o.3)
                .unwrap_or(offs.len() - 1)
        } else {
            offs.iter()
                .position(|o| x >= o.0 && x < o.0 + o.2)
                .unwrap_or(
                    if (x < offs[0].0) == (offs[0].0 <= offs[offs.len() - 1].0) {
                        0
                    } else {
                        offs.len() - 1
                    },
                )
        };
        (i, x - offs[i].0, y - offs[i].1)
    }

    /// Byte of a line nearest to a point in line coordinates.
    fn hit_line(
        &mut self,
        sh: &mut Shared,
        src: &dyn Source,
        line: usize,
        x: f32,
        y: f32,
    ) -> (Pos, bool) {
        let (piece, x, y) = self.piece_at(sh, src, line, x, y);
        let laid = self.lay(sh, src, line, piece);
        let (at, up) = laid.hit(x, y);
        (Pos::new(line, laid.base + at), up)
    }

    fn step(
        &mut self,
        sh: &mut Shared,
        src: &dyn Source,
        pos: Pos,
        up: bool,
        forward: bool,
        word: bool,
    ) -> (Pos, bool) {
        let mut piece = self.piece_of(sh, src, pos.line, pos.byte);
        loop {
            let laid = self.lay(sh, src, pos.line, piece);
            if pos.byte >= laid.base
                && let Some((at, up)) = laid.step(pos.byte - laid.base, up, forward, word)
            {
                return (Pos::new(pos.line, laid.base + at), up);
            }
            // The edge of a piece of a long line: carry on in its neighbour.
            if forward && piece + 1 < self.pieces(src, pos.line) {
                piece += 1;
            } else if !forward && piece > 0 && pos.byte > 0 {
                piece -= 1;
            } else {
                break;
            }
            let laid = self.lay(sh, src, pos.line, piece);
            let edge = if forward {
                laid.base
            } else {
                laid.base + laid.len
            };
            if edge != pos.byte {
                return (Pos::new(pos.line, edge), false);
            }
        }
        let to = if forward {
            match self.next_vis(pos.line, src) {
                Some(l) => Pos::new(l, 0),
                None => Pos::new(pos.line, src.line_len(pos.line)),
            }
        } else {
            match self.prev_vis(pos.line) {
                Some(l) => Pos::new(l, src.line_len(l)),
                None => Pos::new(pos.line, 0),
            }
        };
        (to, false)
    }

    fn vertical(
        &mut self,
        sh: &mut Shared,
        src: &dyn Source,
        pos: Pos,
        up: bool,
        down: bool,
        goal: f32,
    ) -> (Pos, bool) {
        let row_h = sh.style.row_h;
        let (_, y, _) = self.caret_xy(sh, src, pos, up);
        let ty = y + row_h * 0.5 + if down { row_h } else { -row_h };
        if ty >= 0.0 && ty < self.line_height(sh, src, pos.line) {
            return self.hit_line(sh, src, pos.line, goal, ty);
        }
        if down {
            match self.next_vis(pos.line, src) {
                Some(l) => self.hit_line(sh, src, l, goal, row_h * 0.5),
                None => (Pos::new(pos.line, src.line_len(pos.line)), false),
            }
        } else {
            match self.prev_vis(pos.line) {
                Some(l) => {
                    let h = self.line_height(sh, src, l);
                    self.hit_line(sh, src, l, goal, h - row_h * 0.5)
                }
                None => (Pos::new(pos.line, 0), false),
            }
        }
    }

    fn moved(
        &mut self,
        sh: &mut Shared,
        src: &dyn Source,
        pos: Pos,
        up: bool,
        motion: Motion,
        goal: f32,
    ) -> (Pos, bool) {
        let row_h = sh.style.row_h;
        match motion {
            Motion::Left => self.step(sh, src, pos, up, false, false),
            Motion::Right => self.step(sh, src, pos, up, true, false),
            Motion::WordLeft => self.step(sh, src, pos, up, false, true),
            Motion::WordRight => self.step(sh, src, pos, up, true, true),
            Motion::Up => self.vertical(sh, src, pos, up, false, goal),
            Motion::Down => self.vertical(sh, src, pos, up, true, goal),
            Motion::PageUp | Motion::PageDown => {
                let rows = ((self.height / row_h) as usize).saturating_sub(1).max(1);
                let mut p = (pos, up);
                for _ in 0..rows {
                    p = self.vertical(sh, src, p.0, p.1, motion == Motion::PageDown, goal);
                }
                p
            }
            Motion::LineStart => {
                if self.wrap {
                    let (_, y, _) = self.caret_xy(sh, src, pos, up);
                    let (p, _) = self.hit_line(sh, src, pos.line, 0.0, y + row_h * 0.5);
                    (p, false)
                } else {
                    (Pos::new(pos.line, 0), false)
                }
            }
            Motion::LineEnd => {
                if self.wrap {
                    let (_, y, _) = self.caret_xy(sh, src, pos, up);
                    self.hit_line(sh, src, pos.line, f32::MAX, y + row_h * 0.5)
                } else {
                    (Pos::new(pos.line, src.line_len(pos.line)), false)
                }
            }
            Motion::DocStart => (Pos::new(0, 0), false),
            Motion::DocEnd => {
                let mut l = src.len_lines().saturating_sub(1);
                if let Some(r) = self.hidden(l) {
                    l = r.start - 1;
                }
                (Pos::new(l, src.line_len(l)), false)
            }
        }
    }

    fn normalize(&mut self) {
        if self.sels.len() < 2 {
            return;
        }
        let primary = self.sels[0];
        self.sels.sort_by_key(|s| s.start());
        let mut out: Vec<Sel> = Vec::with_capacity(self.sels.len());
        for s in self.sels.drain(..) {
            match out.last_mut() {
                Some(last)
                    if s.start() < last.end()
                        || s.start() == last.start()
                        || (s.start() == last.end() && s.is_empty()) =>
                {
                    let (a, b) = (last.start(), last.end().max(s.end()));
                    *last = if last.head < last.anchor {
                        Sel::new(b, a)
                    } else {
                        Sel::new(a, b)
                    };
                }
                _ => out.push(s),
            }
        }
        let at = out
            .iter()
            .position(|s| s.start() <= primary.head && primary.head <= s.end())
            .unwrap_or(0);
        out.swap(0, at);
        self.sels = out;
    }

    fn view_to_pos(
        &mut self,
        sh: &mut Shared,
        src: &dyn Source,
        x: f32,
        y: f32,
    ) -> (Pos, bool, f32, f32) {
        let slot = self
            .slots
            .iter()
            .find(|s| y < s.y + s.h)
            .or(self.slots.last())
            .copied()
            .unwrap_or(Slot {
                line: self.top,
                y: 0.0,
                h: sh.style.row_h,
            });
        let lx = x - self.gutter - Self::pad(sh) + self.scroll_x;
        let ly = (y - slot.y).clamp(0.0, slot.h - 1.0);
        let (pos, up) = self.hit_line(sh, src, slot.line, lx, ly);
        (pos, up, lx, ly)
    }

    fn grapheme_before(&mut self, src: &dyn Source, pos: Pos) -> Pos {
        if pos.byte == 0 {
            return match pos.line.checked_sub(1) {
                Some(l) => Pos::new(l, src.line_len(l)),
                None => pos,
            };
        }
        // A cluster can be long (many combining marks): read further back
        // while the last cluster fills what was read, up to 64 KiB.
        let mut back = 64;
        loop {
            let from = src.floor_boundary(pos.line, pos.byte.saturating_sub(back));
            self.buf.clear();
            src.read(pos.line, from..pos.byte, &mut self.buf);
            let last = self.buf.graphemes(true).next_back().map_or(1, str::len);
            if from == 0 || last < self.buf.len() || back >= MAX_CLUSTER {
                return Pos::new(pos.line, pos.byte - last.max(1).min(pos.byte));
            }
            back *= 4;
        }
    }

    fn grapheme_after(&mut self, src: &dyn Source, pos: Pos) -> Pos {
        let len = src.line_len(pos.line);
        if pos.byte >= len {
            return if pos.line + 1 < src.len_lines() {
                Pos::new(pos.line + 1, 0)
            } else {
                pos
            };
        }
        let mut ahead = 64;
        loop {
            let to = src.floor_boundary(pos.line, (pos.byte + ahead).min(len));
            let to = if to <= pos.byte { len } else { to };
            self.buf.clear();
            src.read(pos.line, pos.byte..to, &mut self.buf);
            let first = self.buf.graphemes(true).next().map_or(1, str::len);
            if to >= len || first < self.buf.len() || ahead >= MAX_CLUSTER {
                return Pos::new(pos.line, pos.byte + first.max(1));
            }
            ahead *= 4;
        }
    }

    /// Replace every selection (or what `grow` makes of an empty one).
    fn changes(&mut self, src: &dyn Source, text: &str, grow: Option<bool>) -> Option<Intent> {
        let mut sels = self.sels.clone();
        sels.sort_by_key(|s| s.start());
        let mut out: Vec<Change> = Vec::new();
        for s in sels {
            let (mut a, mut b) = (s.start(), s.end());
            if s.is_empty() {
                match grow {
                    Some(false) => a = self.grapheme_before(src, a),
                    Some(true) => b = self.grapheme_after(src, b),
                    None => {}
                }
            }
            if a == b && text.is_empty() {
                continue;
            }
            match out.last_mut() {
                Some(last) if a < last.end => last.end = last.end.max(b),
                _ => out.push(Change {
                    start: a,
                    end: b,
                    text: text.to_owned(),
                }),
            }
        }
        (!out.is_empty()).then_some(Intent::Changes(out))
    }

    /// The text of `from..to` (positions in order).
    fn text_between(src: &dyn Source, from: Pos, to: Pos, out: &mut String) {
        for line in from.line..=to.line {
            let a = if line == from.line { from.byte } else { 0 };
            let b = if line == to.line {
                to.byte
            } else {
                src.line_len(line)
            };
            src.read(line, a..b, out);
            if line != to.line {
                out.push('\n');
            }
        }
    }

    /// What a copy takes, as the WebView editor does: the text of every
    /// non-empty selection, in document order, joined by line breaks; when
    /// every selection is empty, the whole lines of the carets (once per
    /// line), marked line-wise. Also returns the ranges a cut removes (a
    /// line-wise cut takes the line break too).
    pub fn copy(&self, src: &dyn Source) -> (Clip, Vec<(Pos, Pos)>) {
        let mut sels = self.sels.clone();
        sels.sort_by_key(|s| s.start());
        let mut parts = Vec::new();
        let mut ranges = Vec::new();
        for s in sels.iter().filter(|s| !s.is_empty()) {
            let mut text = String::new();
            Self::text_between(src, s.start(), s.end(), &mut text);
            parts.push(text);
            ranges.push((s.start(), s.end()));
        }
        let linewise = parts.is_empty();
        if linewise {
            let last = src.len_lines().saturating_sub(1);
            let mut upto = None;
            for s in &sels {
                let line = s.head.line;
                if upto.is_some_and(|u| line <= u) {
                    continue;
                }
                upto = Some(line);
                let mut text = String::new();
                src.read(line, 0..src.line_len(line), &mut text);
                parts.push(text);
                let end = if line < last {
                    Pos::new(line + 1, 0)
                } else {
                    Pos::new(line, src.line_len(line))
                };
                ranges.push((Pos::new(line, 0), end));
            }
        }
        (
            Clip {
                text: parts.join("\n"),
                linewise,
            },
            ranges,
        )
    }

    /// The edit of a cut: the ranges [`View::copy`] took.
    pub fn cut(&mut self, sh: &mut Shared, src: &dyn Source) -> Option<Intent> {
        self.sync(sh, src);
        let (clip, ranges) = self.copy(src);
        sh.linewise_clip = clip.linewise.then(|| clip.text.clone());
        let changes: Vec<Change> = ranges
            .into_iter()
            .filter(|(a, b)| a != b)
            .map(|(start, end)| Change {
                start,
                end,
                text: String::new(),
            })
            .collect();
        (!changes.is_empty()).then_some(Intent::Changes(changes))
    }

    /// A paste, as the WebView editor does: the text of a line-wise copy
    /// goes above each caret's line; text with one line per selection is
    /// spread over the selections; otherwise every selection gets it all
    /// (one selection: the core's paste).
    fn paste(&mut self, sh: &Shared, src: &dyn Source, text: String) -> Option<Intent> {
        let mut sels = self.sels.clone();
        sels.sort_by_key(|s| s.start());
        if sh.linewise_clip.as_deref() == Some(text.as_str()) && sels.iter().all(|s| s.is_empty()) {
            let mut changes: Vec<Change> = Vec::new();
            for s in &sels {
                let at = Pos::new(s.head.line, 0);
                if changes.last().is_some_and(|c| c.start == at) {
                    continue;
                }
                changes.push(Change {
                    start: at,
                    end: at,
                    text: format!("{text}\n"),
                });
            }
            return Some(Intent::Changes(changes));
        }
        if sels.len() > 1 {
            let lines: Vec<&str> = text.split('\n').collect();
            if lines.len() == sels.len() {
                let changes = sels
                    .iter()
                    .zip(lines)
                    .map(|(s, line)| Change {
                        start: s.start(),
                        end: s.end(),
                        text: line.to_owned(),
                    })
                    .collect();
                return Some(Intent::Changes(changes));
            }
            return self.changes(src, &text, None);
        }
        Some(Intent::Paste(text))
    }

    /// The end of a press: a text drag drops its text; a press inside the
    /// selection that did not move places the caret.
    fn release(&mut self, src: &dyn Source, copy: bool) -> Option<Intent> {
        let drag = self.text_drag.take()?;
        let Some(drop) = drag.drop.filter(|d| *d != drag.press) else {
            self.sels = vec![Sel::caret(drag.press)];
            self.goal_x = None;
            return None;
        };
        if !copy && drop >= drag.from && drop <= drag.to {
            return None; // dropped onto itself
        }
        let mut text = String::new();
        Self::text_between(src, drag.from, drag.to, &mut text);
        let insert = Change {
            start: drop,
            end: drop,
            text,
        };
        let remove = Change {
            start: drag.from,
            end: drag.to,
            text: String::new(),
        };
        let (changes, select) = if copy {
            (vec![insert], 0)
        } else if drop < drag.from {
            (vec![insert, remove], 0)
        } else {
            (vec![remove, insert], 1)
        };
        Some(Intent::Drop { changes, select })
    }

    /// A press inside the selection waits for its release.
    pub fn text_drag_pending(&self) -> bool {
        self.text_drag.is_some()
    }

    /// Where dragged text would be dropped, for the host to show.
    pub fn drop_target(&self) -> Option<Pos> {
        self.text_drag.and_then(|d| d.drop)
    }

    /// Handle input. Motions and scrolling change the view; an edit is
    /// returned for the host to apply to the core.
    pub fn act(&mut self, sh: &mut Shared, src: &dyn Source, action: Action) -> Option<Intent> {
        self.sync(sh, src);
        let intent = match action {
            Action::Text(t) | Action::Commit(t) => {
                self.preedit = None;
                // At every caret: the core applies its typing rules at each
                // (NF-R12), as one undo step.
                (!t.is_empty()).then_some(Intent::Type(t))
            }
            Action::Paste(t) => self.paste(sh, src, t),
            Action::Newline => Some(Intent::Newline),
            Action::Backspace => Some(Intent::Backspace),
            Action::Delete => Some(Intent::Delete),
            Action::DeleteWordBack => {
                self.sels.truncate(1);
                Some(Intent::DeleteWordBack)
            }
            Action::Tab => Some(Intent::Indent),
            Action::Undo => Some(Intent::Undo),
            Action::Redo => Some(Intent::Redo),
            Action::AcceptGhost => self.ghost.take().map(Intent::Paste),
            Action::Lines(op) => {
                self.goal_x = None;
                crate::line_op(src, &self.sels, op)
            }
            Action::Comment(kind, tokens) => {
                self.goal_x = None;
                crate::comment_op(src, &self.sels, &tokens, kind)
            }
            Action::Preedit(t) => {
                self.preedit = (!t.is_empty()).then_some(t);
                None
            }
            Action::Move(motion, extend) => {
                let vertical = matches!(
                    motion,
                    Motion::Up | Motion::Down | Motion::PageUp | Motion::PageDown
                );
                let goal = match (vertical, self.goal_x) {
                    (true, Some(g)) => g,
                    (true, None) => {
                        self.caret_xy(sh, src, self.sels[0].head, self.sels[0].upstream)
                            .0
                    }
                    _ => 0.0,
                };
                for i in 0..self.sels.len() {
                    let s = self.sels[i];
                    let (head, upstream) = if !extend
                        && !s.is_empty()
                        && matches!(motion, Motion::Left | Motion::Right)
                    {
                        (
                            if motion == Motion::Left {
                                s.start()
                            } else {
                                s.end()
                            },
                            false,
                        )
                    } else {
                        let g = if vertical && i > 0 {
                            self.caret_xy(sh, src, s.head, s.upstream).0
                        } else {
                            goal
                        };
                        self.moved(sh, src, s.head, s.upstream, motion, g)
                    };
                    self.sels[i] = Sel {
                        anchor: if extend { s.anchor } else { head },
                        head,
                        upstream,
                    };
                }
                self.goal_x = vertical.then_some(goal);
                self.normalize();
                self.reveal(sh, src);
                None
            }
            Action::Press { x, y, .. }
                if y < self.sticky_h && x >= self.gutter && !self.sticky_lines.is_empty() =>
            {
                // A pinned header: go to it, as the WebView editor does.
                let row = ((y / sh.style.row_h) as usize).min(self.sticky_lines.len() - 1);
                let line = self.sticky_lines[row];
                self.sels = vec![Sel::caret(Pos::new(line, 0))];
                self.scroll_to_line(line);
                None
            }
            Action::Press {
                x,
                y,
                extend,
                add,
                clicks,
            } => {
                let (pos, upstream, lx, ly) = self.view_to_pos(sh, src, x, y);
                // A single press inside the one selection may start a drag
                // of its text: decided on release.
                let s0 = self.sels[0];
                if clicks == 1
                    && !extend
                    && !add
                    && self.sels.len() == 1
                    && !s0.is_empty()
                    && s0.start() < pos
                    && pos < s0.end()
                {
                    self.text_drag = Some(TextDrag {
                        from: s0.start(),
                        to: s0.end(),
                        press: pos,
                        drop: None,
                    });
                    return None;
                }
                self.text_drag = None;
                let mut sel = Sel {
                    anchor: pos,
                    head: pos,
                    upstream,
                };
                if clicks == 2 {
                    let (piece, px, py) = self.piece_at(sh, src, pos.line, lx, ly);
                    let laid = self.lay(sh, src, pos.line, piece);
                    let w = laid.word_at(px, py);
                    sel = Sel::new(
                        Pos::new(pos.line, laid.base + w.start),
                        Pos::new(pos.line, laid.base + w.end),
                    );
                } else if clicks >= 3 {
                    sel = Sel::new(
                        Pos::new(pos.line, 0),
                        Pos::new(pos.line, src.line_len(pos.line)),
                    );
                }
                self.column = (add && !extend && clicks == 1).then_some((pos.line, lx));
                if extend {
                    self.sels[0].head = pos;
                    self.sels[0].upstream = upstream;
                } else if add {
                    self.sels.insert(0, sel);
                } else {
                    self.sels = vec![sel];
                }
                self.goal_x = None;
                self.normalize();
                None
            }
            Action::Drag { x, y } => {
                let (pos, upstream, lx, _) = self.view_to_pos(sh, src, x, y);
                if let Some((line, ax)) = self.column {
                    // Alt+drag: one selection per line between the press
                    // and the pointer, from the press's column to the
                    // pointer's (CodeMirror's rectangular selection).
                    if pos.line != line || (lx - ax).abs() >= sh.char_w * 0.5 {
                        self.column_select(sh, src, line, ax, pos.line, lx);
                    }
                    return None;
                }
                if let Some(drag) = &mut self.text_drag {
                    drag.drop = Some(pos);
                    return None;
                }
                self.sels[0].head = pos;
                self.sels[0].upstream = upstream;
                self.normalize();
                None
            }
            Action::Release { copy } => {
                self.column = None;
                self.release(src, copy)
            }
            Action::SelectAll => {
                let last = src.len_lines().saturating_sub(1);
                self.sels = vec![Sel::new(Pos::new(0, 0), Pos::new(last, src.line_len(last)))];
                None
            }
            Action::AddCaret(down) => {
                let edge = if down {
                    self.sels.iter().map(|s| s.head).max()
                } else {
                    self.sels.iter().map(|s| s.head).min()
                };
                if let Some(from) = edge {
                    let x = self.caret_xy(sh, src, from, false).0;
                    let (to, _) = self.vertical(sh, src, from, false, down, x);
                    if to.line != from.line {
                        self.sels.push(Sel::caret(to));
                        self.normalize();
                    }
                }
                None
            }
            Action::Collapse => {
                self.sels.truncate(1);
                self.ghost = None;
                None
            }
            Action::Scroll { dx, dy } => {
                self.scroll(sh, src, dx, dy);
                None
            }
        };
        if intent.is_some() {
            self.ghost = None;
        }
        intent
    }

    pub fn scroll(&mut self, sh: &mut Shared, src: &dyn Source, dx: f32, dy: f32) {
        self.sync(sh, src);
        self.restore(sh, src);
        if !self.wrap {
            let max = (self.max_w - self.text_width(sh) + sh.char_w * 4.0).max(self.scroll_x);
            self.scroll_x = (self.scroll_x + dx).clamp(0.0, max.max(0.0));
        }
        self.top_px += dy;
        self.settle(sh, src);
    }

    /// Put the top back where the remembered byte of a long wrapped top
    /// line now is.
    fn restore(&mut self, sh: &mut Shared, src: &dyn Source) {
        if let Some((line, byte, dy)) = self.anchor.take()
            && self.wrap
            && line == self.top
            && line < src.len_lines()
        {
            let byte = src.floor_boundary(line, byte.min(src.line_len(line)));
            let (_, y, _) = self.caret_xy(sh, src, Pos::new(line, byte), false);
            self.top_px = y + dy;
        }
    }

    /// Remember the top of a long wrapped top line as a byte (see
    /// [`View::restore`]).
    fn remember(&mut self, sh: &mut Shared, src: &dyn Source) {
        self.anchor = None;
        if self.wrap && self.top < src.len_lines() && self.pieces(src, self.top) > 1 {
            let (pos, _) = self.hit_line(sh, src, self.top, 0.0, self.top_px);
            let (_, y, _) = self.caret_xy(sh, src, pos, false);
            self.anchor = Some((self.top, pos.byte, self.top_px - y));
        }
    }

    /// Bring the anchor back to a line and an offset inside that line.
    fn settle(&mut self, sh: &mut Shared, src: &dyn Source) {
        while self.top_px < 0.0 {
            match self.prev_vis(self.top) {
                Some(l) => {
                    self.top = l;
                    self.top_px += self.line_height(sh, src, l);
                }
                None => self.top_px = 0.0,
            }
        }
        loop {
            let h = self.line_height(sh, src, self.top);
            if self.top_px < h {
                break;
            }
            match self.next_vis(self.top, src) {
                Some(l) => {
                    self.top = l;
                    self.top_px -= h;
                }
                None => {
                    self.top_px = (h - sh.style.row_h).max(0.0).min(self.top_px);
                    break;
                }
            }
        }
        self.top_px = self.top_px.round();
    }

    /// Scroll so the primary caret is in view.
    pub fn reveal(&mut self, sh: &mut Shared, src: &dyn Source) {
        self.sync(sh, src);
        self.restore(sh, src);
        let head = self.sels[0].head;
        let row_h = sh.style.row_h;
        let (cx, cy, _) = self.caret_xy(sh, src, head, self.sels[0].upstream);
        if !self.wrap {
            let w = self.text_width(sh);
            let margin = sh.char_w * 4.0;
            if cx < self.scroll_x {
                self.scroll_x = (cx - margin).max(0.0);
            } else if cx > self.scroll_x + w - sh.char_w {
                self.scroll_x = cx - w + margin;
            }
        }
        if head.line < self.top || (head.line == self.top && cy < self.top_px) {
            self.top = head.line;
            self.top_px = cy;
            return;
        }
        // Distance from the anchor to the caret row, walking at most a
        // screen of lines.
        let mut dist = -self.top_px;
        let mut line = self.top;
        let mut far = false;
        while line != head.line {
            dist += self.line_height(sh, src, line);
            if dist > self.height {
                far = true;
                break;
            }
            match self.next_vis(line, src) {
                Some(l) if l <= head.line => line = l,
                _ => break,
            }
        }
        if far || dist + cy + row_h > self.height {
            self.top = head.line;
            self.top_px = cy + row_h - (self.height / row_h).floor() * row_h;
            self.settle(sh, src);
        }
    }

    /// Rectangle of the primary caret in view pixels (for the IME window).
    pub fn caret_rect(
        &mut self,
        sh: &mut Shared,
        src: &dyn Source,
    ) -> Option<(f32, f32, f32, f32)> {
        let head = self.sels[0].head;
        let slot = *self.slots.iter().find(|s| s.line == head.line)?;
        // During composition the caret is after the pre-edit text.
        let (x, y, h) = self.caret_xy(
            sh,
            src,
            head,
            self.sels[0].upstream && self.preedit.is_none(),
        );
        Some((
            self.gutter + Self::pad(sh) - self.scroll_x + x,
            slot.y + y,
            1.0,
            h,
        ))
    }

    /// Fraction of the document above the view and the fraction shown.
    pub fn scroll_fraction(&self, src: &dyn Source) -> (f32, f32) {
        let lines = src.len_lines().max(1) as f32;
        (
            self.top as f32 / lines,
            (self.slots.len() as f32 / lines).min(1.0),
        )
    }

    pub fn paint(&mut self, sh: &mut Shared, src: &dyn Source, scene: &mut Scene) {
        sh.begin_frame();
        self.sync(sh, src);
        self.restore(sh, src);
        self.settle(sh, src);
        scene.clear();
        let (built, hits) = (sh.built, sh.hits);
        let mut stats = PaintStats::default();
        let row_h = sh.style.row_h;
        let pad = Self::pad(sh);
        let colors = sh.colors.clone();
        scene.below.push(Rect {
            x: 0.0,
            y: 0.0,
            w: self.width,
            h: self.height,
            color: colors.bg,
        });
        self.slots.clear();
        self.notes.clear();
        self.max_w = 0.0;
        let text_x = self.gutter + pad - self.scroll_x;
        let clip_l = self.gutter;
        let caret_w = (sh.style.font_px / 9.0).round().max(1.0);
        let mut sels = self.sels.clone();
        sels.sort_by_key(|s| s.start());
        let single_caret = self.sels.len() == 1 && self.sels[0].is_empty();
        let mut y = -self.top_px;
        let mut line = self.top;
        loop {
            let mut offs = self.offsets(sh, src, line);
            if offs.len() > 1 {
                // Laying out a piece replaces its estimated size by the real
                // one, which moves the pieces after it. Settle before
                // drawing, so that what is drawn is what a click will hit.
                for _ in 0..4 {
                    for (i, o) in offs.iter().enumerate() {
                        let (ox, oy) = (text_x + o.0, y + o.1);
                        if oy + o.3 > 0.0
                            && oy < self.height
                            && ox + o.2 > clip_l
                            && ox < self.width
                        {
                            self.lay(sh, src, line, i);
                        }
                    }
                    let now = self.offsets(sh, src, line);
                    let settled = now == offs;
                    offs = now;
                    if settled {
                        break;
                    }
                }
            }
            let h: f32 = if self.wrap {
                offs.iter().map(|o| o.3).sum()
            } else {
                row_h
            };
            self.slots.push(Slot { line, y, h });
            stats.lines += 1;
            if self.current_line && single_caret && self.sels[0].head.line == line {
                scene.below.push(Rect {
                    x: 0.0,
                    y,
                    w: self.width,
                    h,
                    color: colors.current_line,
                });
            }
            self.marks.background = None;
            self.marks.gutter.clear();
            self.marks.guides = None;
            self.marks.placed_guides.clear();
            self.marks.note = None;
            src.marks(line, &mut self.marks);
            for g in &self.marks.placed_guides {
                // A band fills its columns; a line is one pixel wide, or
                // as wide as the caret for the active scope.
                let x = (text_x + g.column as f32 * sh.char_w).round();
                let w = if g.band > 0 {
                    (text_x + (g.column + g.band) as f32 * sh.char_w).round() - x
                } else if g.active {
                    caret_w.max(2.0)
                } else {
                    1.0
                };
                let x0 = x.max(clip_l);
                if x + w > x0 && x0 < self.width {
                    scene.below.push(Rect {
                        x: x0,
                        y,
                        w: x + w - x0,
                        h,
                        color: g.color,
                    });
                }
            }
            if let Some(g) = self.marks.guides {
                // One pixel wide, the line's full height, at each level's
                // first column (text columns are `char_w` wide).
                for level in 0..g.levels {
                    let x = (text_x + f32::from(level) * f32::from(g.unit) * sh.char_w).round();
                    if x >= clip_l && x < self.width {
                        scene.below.push(Rect {
                            x,
                            y,
                            w: 1.0,
                            h,
                            color: g.color,
                        });
                    }
                }
            }
            if let Some(color) = self.marks.background {
                scene.below.push(Rect {
                    x: 0.0,
                    y,
                    w: self.width,
                    h,
                    color,
                });
            }
            let n = offs.len();
            for (i, o) in offs.iter().enumerate() {
                let (ox, oy) = (text_x + o.0, y + o.1);
                if n > 1
                    && (oy + o.3 <= 0.0
                        || oy >= self.height
                        || ox + o.2 <= clip_l
                        || ox >= self.width)
                {
                    continue;
                }
                let laid = self.lay(sh, src, line, i);
                stats.pieces += 1;
                self.max_w = self.max_w.max(o.0 + laid.width);
                let (a, b) = (laid.base, laid.base + laid.len);
                for &(bx, by, bw, bh, color) in &laid.back {
                    let x0 = (ox + bx).max(clip_l);
                    if ox + bx + bw > x0 {
                        scene.below.push(Rect {
                            x: x0,
                            y: oy + by,
                            w: ox + bx + bw - x0,
                            h: bh,
                            color,
                        });
                    }
                }
                for s in &sels {
                    let (ss, se) = (s.start(), s.end());
                    if !s.is_empty() && ss.line <= line && se.line >= line {
                        let from = if ss.line < line {
                            a
                        } else {
                            ss.byte.clamp(a, b)
                        };
                        let to = if se.line > line {
                            b
                        } else {
                            se.byte.clamp(a, b)
                        };
                        let mut right = ox;
                        laid.range_rects(from - a, to - a, |rx, ry, rw, rh| {
                            right = right.max(ox + rx + rw);
                            let x0 = (ox + rx).max(clip_l);
                            if ox + rx + rw > x0 {
                                scene.below.push(Rect {
                                    x: x0,
                                    y: oy + ry,
                                    w: ox + rx + rw - x0,
                                    h: rh,
                                    color: colors.selection,
                                });
                            }
                        });
                        // The line break is part of the selection.
                        if se.line > line && i + 1 == n && to == b {
                            let (cx, cy, ch) = laid.caret(b - a, false);
                            let x0 = (ox + cx).max(clip_l);
                            scene.below.push(Rect {
                                x: x0,
                                y: oy + cy,
                                w: (sh.char_w * 0.6).round(),
                                h: ch,
                                color: colors.selection,
                            });
                        }
                    }
                    if s.head.line != line {
                        continue;
                    }
                    let up = s.upstream && self.preedit.is_none();
                    let (k, cx, cy, ch) = self.caret_in(sh, src, line, s.head.byte, up);
                    if k == i && ox + cx >= clip_l {
                        scene.carets.push(Rect {
                            x: ox + cx,
                            y: oy + cy,
                            w: caret_w,
                            h: ch,
                            color: colors.caret,
                        });
                    }
                }
                for g in &laid.glyphs {
                    let (gx, gy) = (ox + g.x, oy + g.y);
                    if gx < clip_l
                        || gx >= self.width
                        || gy >= self.height
                        || gy + (g.slot.h as f32) <= 0.0
                    {
                        continue;
                    }
                    scene.glyphs.push(Quad {
                        x: gx,
                        y: gy,
                        w: g.slot.w as f32,
                        h: g.slot.h as f32,
                        u: g.slot.u as f32,
                        v: g.slot.v as f32,
                        color: g.color,
                    });
                }
                for (ux, uy, uw, color) in &laid.under {
                    let x0 = (ox + ux).max(clip_l);
                    if ox + ux + uw > x0 {
                        scene.above.push(Rect {
                            x: x0,
                            y: oy + uy,
                            w: ox + ux + uw - x0,
                            h: caret_w,
                            color: *color,
                        });
                    }
                }
                if i + 1 == n
                    && let Some(note) = self.marks.note.take()
                {
                    self.paint_note(sh, scene, line, &note, &laid, (ox, oy));
                }
            }
            // Line number, right-aligned in the gutter.
            let number = if self.numbers {
                (line + 1).to_string()
            } else {
                String::new()
            };
            self.deco.clear();
            let number_color = if self.sels[0].head.line == line {
                colors.fg
            } else {
                colors.gutter_fg
            };
            self.deco.spans.push((0..number.len(), number_color));
            let num = sh.lay(0, &number, &self.deco, None);
            let nx = (self.gutter - sh.char_w - num.width).round();
            for g in &num.glyphs {
                scene.glyphs.push(Quad {
                    x: nx + g.x,
                    y: y + g.y,
                    w: g.slot.w as f32,
                    h: g.slot.h as f32,
                    u: g.slot.u as f32,
                    v: g.slot.v as f32,
                    color: g.color,
                });
            }
            let marks = std::mem::take(&mut self.marks.gutter);
            for m in &marks {
                self.paint_mark(sh, scene, m, y, h);
            }
            self.marks.gutter = marks;
            y += h;
            if y >= self.height {
                break;
            }
            match self.next_vis(line, src) {
                Some(l) => line = l,
                None => break,
            }
        }
        if colors.gutter_bg != colors.bg {
            scene.below.push(Rect {
                x: 0.0,
                y: 0.0,
                w: self.gutter,
                h: self.height,
                color: colors.gutter_bg,
            });
        }
        self.paint_sticky(sh, src, scene);
        // The drop point of dragged text: a caret that does not blink.
        if let Some(drop) = self.drop_target()
            && let Some((x, y, h)) = self.point_of(sh, src, drop)
        {
            scene.above.push(Rect {
                x,
                y,
                w: (sh.char_w / 8.0).max(1.0).round() + 1.0,
                h,
                color: colors.caret,
            });
        }
        self.remember(sh, src);
        stats.glyphs = scene.glyphs.len();
        stats.built = sh.built - built;
        stats.hits = sh.hits - hits;
        self.stats = stats;
    }

    /// A line's note, after the end of its last row, `laid` at `at`.
    fn paint_note(
        &mut self,
        sh: &mut Shared,
        scene: &mut Scene,
        line: usize,
        note: &crate::LineNote,
        laid: &Laid,
        at: (f32, f32),
    ) {
        let row_h = sh.style.row_h;
        let row = laid.rows.saturating_sub(1) as f32 * row_h;
        // Past everything drawn on the row: with text in both directions
        // the end of the line is not its right edge.
        let (caret, _, _) = laid.caret(laid.len, false);
        let end = laid
            .glyphs
            .iter()
            .filter(|g| g.y + g.slot.h as f32 * 0.5 >= row)
            .map(|g| g.x + g.slot.w as f32)
            .fold(caret, f32::max);
        let x = (at.0 + end + sh.char_w * NOTE_GAP).round();
        let y = at.1 + row;
        let room = self.width - sh.char_w - x;
        if x < self.gutter || room < sh.char_w * NOTE_LEAST || y + row_h <= 0.0 || y >= self.height
        {
            return;
        }
        let label = sh.label(&note.text, note.color, room);
        for g in &label.glyphs {
            scene.glyphs.push(Quad {
                x: x + g.x,
                y: y + g.y,
                ..*g
            });
        }
        self.notes.push((line, x, y, label.width));
    }

    /// The line whose note is at a point of the view.
    pub fn note_at(&self, sh: &Shared, x: f32, y: f32) -> Option<usize> {
        let row_h = sh.style.row_h;
        let found = self.notes.iter().find(|(_, nx, ny, w)| {
            y >= self.sticky_h && (*nx..nx + w).contains(&x) && (*ny..ny + row_h).contains(&y)
        });
        found.map(|(line, ..)| *line)
    }

    /// Sticky scroll: the enclosing scopes' header lines over the top of the
    /// text, outermost first. What the frame drew under them is cut away;
    /// each header shows its first row.
    fn paint_sticky(&mut self, sh: &mut Shared, src: &dyn Source, scene: &mut Scene) {
        self.sticky_lines.clear();
        self.sticky_h = 0.0;
        if !self.sticky {
            return;
        }
        let row_h = sh.style.row_h;
        let tab = sh.style.tab_width;
        let max = ((self.height / row_h) as usize / 3).min(crate::structure::MAX_STICKY);
        // Headers cover lines: settle on the line under the last header.
        let mut lines = Vec::new();
        for _ in 0..2 {
            let y = lines.len() as f32 * row_h;
            let Some(top) = self.line_at(y.max(0.0)) else {
                return;
            };
            lines = crate::structure::sticky_lines(src, top, tab, max);
        }
        if lines.is_empty() {
            return;
        }
        let h = lines.len() as f32 * row_h;
        let left = self.gutter;
        let clip = |r: &mut Rect| {
            if r.x + r.w <= left || r.y >= h {
                return true;
            }
            if r.y + r.h <= h {
                return false;
            }
            r.h -= h - r.y;
            r.y = h;
            true
        };
        scene.below.retain_mut(clip);
        scene.above.retain_mut(clip);
        scene.carets.retain_mut(clip);
        scene.glyphs.retain(|g| g.x < left || g.y >= h);
        let colors = sh.colors.clone();
        scene.below.push(Rect {
            x: left,
            y: 0.0,
            w: self.width - left,
            h,
            color: colors.bg,
        });
        scene.above.push(Rect {
            x: left,
            y: h - 1.0,
            w: self.width - left,
            h: 1.0,
            color: colors.gutter_fg,
        });
        let text_x = self.gutter + Self::pad(sh) - self.scroll_x;
        for (i, &line) in lines.iter().enumerate() {
            let y = i as f32 * row_h;
            let laid = self.lay(sh, src, line, 0);
            for g in &laid.glyphs {
                let (gx, gy) = (text_x + g.x, y + g.y);
                if gx < left || gx >= self.width || g.y >= row_h {
                    continue;
                }
                scene.glyphs.push(Quad {
                    x: gx,
                    y: gy,
                    w: g.slot.w as f32,
                    h: g.slot.h as f32,
                    u: g.slot.u as f32,
                    v: g.slot.v as f32,
                    color: g.color,
                });
            }
        }
        self.sticky_lines = lines;
        self.sticky_h = h;
    }

    /// One gutter mark on the first row of a line whose top is at `y` and
    /// whose rows are `h` high, from rectangles and glyphs only.
    fn paint_mark(&mut self, sh: &mut Shared, scene: &mut Scene, m: &crate::Mark, y: f32, h: f32) {
        let row_h = sh.style.row_h;
        let col = sh.char_w;
        let cx = if m.column == crate::EDGE_COLUMN {
            (self.gutter - col * 0.5).round()
        } else {
            (col * (f32::from(m.column) + 0.5) + col * 0.25).round()
        };
        let cy = y + (row_h * 0.5).round();
        let r = (row_h * 0.27).min(col * 0.8).round().max(2.0);
        let mut row = |dy: f32, x0: f32, x1: f32| {
            if x1 > x0 {
                scene.above.push(Rect {
                    x: x0,
                    y: cy + dy,
                    w: x1 - x0,
                    h: 1.0,
                    color: m.color,
                });
            }
        };
        match m.shape {
            MarkShape::Swatch(outline) => {
                let side = (2.0 * r).round();
                crate::layout::swatch_rects(
                    ((cx - side * 0.5).round(), (cy - side * 0.5).round(), side),
                    m.color,
                    outline,
                    |x, y, w, h, color| scene.above.push(Rect { x, y, w, h, color }),
                );
            }
            MarkShape::Bar => {
                // The whole line's height, a third of a column wide.
                let w = (col * 0.3).round().max(2.0);
                scene.above.push(Rect {
                    x: (cx - w * 0.5).round(),
                    y,
                    w,
                    h,
                    color: m.color,
                });
            }
            MarkShape::Wedge(above) => {
                // A small triangle on the line's top or bottom edge,
                // pointing at the text: lines were removed there.
                let edge = if above { y } else { y + h };
                let mut i = 0.0;
                while i < r {
                    let len = (r - i) * 1.6;
                    for dy in [-i - 1.0, i] {
                        scene.above.push(Rect {
                            x: cx - r * 0.8,
                            y: edge + dy,
                            w: len,
                            h: 1.0,
                            color: m.color,
                        });
                    }
                    i += 1.0;
                }
            }
            MarkShape::Dot | MarkShape::Ring => {
                let inner = (r - (r / 3.0).round().max(1.5)).max(0.0);
                let mut dy = -r;
                while dy < r {
                    let mid = dy + 0.5;
                    let half = (r * r - mid * mid).max(0.0).sqrt();
                    if m.shape == MarkShape::Dot || mid.abs() >= inner {
                        row(dy, cx - half, cx + half);
                    } else {
                        let gap = (inner * inner - mid * mid).max(0.0).sqrt();
                        row(dy, cx - half, cx - gap);
                        row(dy, cx + gap, cx + half);
                    }
                    dy += 1.0;
                }
            }
            MarkShape::Ribbon => {
                let half = (r * 0.7).round().max(2.0);
                let mut dy = -r;
                while dy < r {
                    // The notch: as deep as half the ribbon is wide.
                    let gap = (dy + 1.0 - (r - half)).max(0.0);
                    row(dy, cx - half, cx - gap);
                    row(dy, cx + gap, cx + half);
                    dy += 1.0;
                }
            }
            MarkShape::Diamond(filled) => {
                let mut dy = -r;
                while dy < r {
                    let mid = dy + 0.5;
                    let half = (r - mid.abs()).max(0.0);
                    let edge = (r / 3.0).round().max(1.5);
                    if filled || half <= edge {
                        row(dy, cx - half, cx + half);
                    } else {
                        row(dy, cx - half, cx - half + edge);
                        row(dy, cx + half - edge, cx + half);
                    }
                    dy += 1.0;
                }
            }
            MarkShape::Arrow => {
                let mut dy = -r;
                while dy < r {
                    let mid = dy + 0.5;
                    let len = (r - mid.abs()) * 1.6;
                    row(dy, cx - r * 0.8, cx - r * 0.8 + len);
                    dy += 1.0;
                }
            }
            MarkShape::Chevron(open) => {
                // Two strokes of one pixel, `r` long: a "v" or a ">".
                let span = (r * 0.6).round().max(2.0);
                let mut i = -span;
                while i <= span {
                    let k = span - i.abs();
                    if open {
                        // "v": the middle column lowest.
                        let y0 = cy - span * 0.5 + k;
                        scene.above.push(Rect {
                            x: cx + i,
                            y: y0,
                            w: 1.0,
                            h: 1.0,
                            color: m.color,
                        });
                    } else {
                        let x0 = cx - span * 0.5 + k;
                        scene.above.push(Rect {
                            x: x0,
                            y: cy + i,
                            w: 1.0,
                            h: 1.0,
                            color: m.color,
                        });
                    }
                    i += 1.0;
                }
            }
            MarkShape::Glyph(c) => {
                let text = c.to_string();
                self.deco.clear();
                self.deco.spans.push((0..text.len(), m.color));
                let laid = sh.lay(0, &text, &self.deco, None);
                let x = (cx - laid.width * 0.5).round();
                for g in &laid.glyphs {
                    scene.glyphs.push(Quad {
                        x: x + g.x,
                        y: y + g.y,
                        w: g.slot.w as f32,
                        h: g.slot.h as f32,
                        u: g.slot.u as f32,
                        v: g.slot.v as f32,
                        color: g.color,
                    });
                }
            }
        }
    }

    /// Select columns `ax..bx` (text x) on every visible line from `a` to
    /// `b`: the primary selection is on `b`'s line, where the pointer is.
    fn column_select(
        &mut self,
        sh: &mut Shared,
        src: &dyn Source,
        a: usize,
        ax: f32,
        b: usize,
        bx: f32,
    ) {
        let mid = sh.style.row_h * 0.5;
        let (first, last) = (a.min(b), a.max(b));
        let mut sels = Vec::new();
        let mut line = first;
        // A drag over a very long document stays bounded by what a drag
        // can cover; a column selection keeps at most this many lines.
        const MAX_COLUMN_LINES: usize = 10_000;
        while sels.len() < MAX_COLUMN_LINES {
            let (from, _) = self.hit_line(sh, src, line, ax, mid);
            let (to, up) = self.hit_line(sh, src, line, bx, mid);
            let mut sel = Sel::new(from, to);
            sel.upstream = up;
            sels.push(sel);
            if line >= last {
                break;
            }
            match self.next_vis(line, src) {
                Some(l) if l <= last => line = l,
                _ => break,
            }
        }
        if b < a {
            sels.reverse();
        }
        // Primary last in document order from the press: put it first.
        if let Some(p) = sels.pop() {
            sels.insert(0, p);
        }
        self.sels = sels;
        self.goal_x = None;
        self.normalize();
    }

    /// The text around the caret for assistive technology: the visible
    /// lines and `margin` lines on either side of the caret. See
    /// [`View::a11y_tree`].
    pub fn a11y_window(&mut self, sh: &mut Shared, src: &dyn Source, margin: usize) -> A11yTree {
        self.a11y_tree(
            sh,
            src,
            &A11yLimits {
                margin,
                whole_lines: 0,
                ..A11yLimits::default()
            },
        )
    }

    /// The visible lines for assistive technology.
    pub fn a11y(&mut self, sh: &mut Shared, src: &dyn Source) -> A11yTree {
        self.a11y_window(sh, src, 0)
    }

    /// Document text for assistive technology, as text runs. Positions are
    /// document-relative: a run is keyed by its line and the byte it starts
    /// at, and its characters are the document's grapheme clusters, so a
    /// position means the same document place whether or not the run is on
    /// screen, laid out, folded or next to inlay hints (which are left out).
    ///
    /// * A document of at most `whole_lines` lines and `whole_bytes` bytes
    ///   is exposed whole. A larger one exposes the visible lines and
    ///   `margin` lines either side of the caret; as the caret moves (by
    ///   the user or by an assistive client) the window follows it.
    /// * Each line is cut into runs of at most [`A11Y_RUN_CHARS`]
    ///   characters (AccessKit counts word starts in a byte). The caret's
    ///   line is exposed completely up to `caret_line_bytes`, beyond that
    ///   in a window of that size around the caret; other lines of a
    ///   windowed document expose their first `line_bytes`.
    /// * Runs of lines on screen carry character positions and widths.
    ///
    /// Reads are bounded by the limits; nothing is kept between calls.
    pub fn a11y_tree(
        &mut self,
        sh: &mut Shared,
        src: &dyn Source,
        limits: &A11yLimits,
    ) -> A11yTree {
        let n = src.len_lines();
        let last = n.saturating_sub(1);
        let row_h = sh.style.row_h;
        let sel = self.sels[0];
        let mut tree = A11yTree {
            x: self.gutter + Self::pad(sh) - self.scroll_x,
            ..Default::default()
        };
        // Whole, or a window.
        let mut whole = n <= limits.whole_lines;
        if whole {
            let mut bytes = 0usize;
            for line in 0..n {
                bytes += src.line_len(line) + 1;
                if bytes > limits.whole_bytes {
                    whole = false;
                    break;
                }
            }
        }
        tree.whole = whole;
        let slots: Vec<Slot> = self.slots.clone();
        let mut lines: Vec<usize> = if whole {
            (0..n).collect()
        } else {
            let mut v: Vec<usize> = slots.iter().map(|s| s.line).collect();
            let (from, to) = (
                sel.head.line.saturating_sub(limits.margin),
                (sel.head.line + limits.margin).min(last),
            );
            v.extend(from..=to);
            v.push(sel.anchor.line);
            v
        };
        lines.sort_unstable();
        lines.dedup();
        for line in lines {
            let len = src.line_len(line);
            let caret_line = line == sel.head.line;
            let (lo, hi) = if whole || (caret_line && len <= limits.caret_line_bytes) {
                (0, len)
            } else if caret_line {
                let block = A11Y_BLOCK;
                let lo =
                    (sel.head.byte.saturating_sub(limits.caret_line_bytes / 2) / block) * block;
                let lo = src.floor_boundary(line, lo.min(len));
                (
                    lo,
                    src.floor_boundary(line, (lo + limits.caret_line_bytes).min(len)),
                )
            } else {
                (0, src.floor_boundary(line, len.min(limits.line_bytes)))
            };
            let slot = slots.iter().find(|s| s.line == line).copied();
            let (y, height) = match slot {
                Some(s) => (s.y, s.h),
                None => ((line as f32 - self.top as f32) * row_h - self.top_px, row_h),
            };
            // Where each document byte is drawn, for lines on screen.
            let mut drawn: Vec<(usize, f32, f32)> = Vec::new();
            let mut rtl = None;
            let mut drawn_end = 0;
            if slot.is_some() {
                let pieces = if caret_line {
                    let k = self.piece_of(sh, src, line, sel.head.byte);
                    if k == 0 { vec![0] } else { vec![0, k] }
                } else {
                    vec![0]
                };
                for k in pieces {
                    let start = self.border(sh, src, line, k);
                    let laid = self.lay(sh, src, line, k);
                    rtl.get_or_insert(laid.is_rtl());
                    laid.doc_clusters(|doc, x, w| drawn.push((start + doc, x, w)));
                }
                drawn.sort_by_key(|d| d.0);
                drawn.dedup_by_key(|d| d.0);
                drawn_end = if self.pieces(src, line) == 1 {
                    len
                } else {
                    drawn.last().map_or(0, |d| d.0)
                };
            }
            let rtl = rtl.unwrap_or_else(|| self.line_rtl(src, line));
            let mut text = String::new();
            src.read(line, lo..hi, &mut text);
            let before = tree.runs.len();
            cut_runs(&text, lo, |start, run: &str| {
                let mut out = A11yLine {
                    line,
                    start,
                    y,
                    height,
                    rtl,
                    visible: slot.is_some(),
                    ..Default::default()
                };
                for_chars(run, |_, clen, word| {
                    if word {
                        out.word_starts.push(out.char_lengths.len() as u8);
                    }
                    out.char_lengths.push(clen as u8);
                });
                out.text = run.to_owned();
                tree.runs.push(out);
            });
            if tree.runs.len() == before {
                // An empty line (or nothing read): one empty run.
                tree.runs.push(A11yLine {
                    line,
                    start: lo,
                    y,
                    height,
                    rtl,
                    visible: slot.is_some(),
                    ..Default::default()
                });
            }
            let count = tree.runs.len() - before;
            for (i, run) in tree.runs[before..].iter_mut().enumerate() {
                run.ends_line = i + 1 == count && hi == len;
                run.complete = lo == 0 && hi == len;
                if !drawn.is_empty() {
                    place(run, &drawn, drawn_end);
                }
            }
        }
        // Selection ends.
        let find = |tree: &A11yTree, pos: Pos| -> Option<(usize, usize)> {
            let i = tree.runs.iter().position(|r| {
                r.line == pos.line
                    && pos.byte >= r.start
                    && (pos.byte < r.start + r.text.len()
                        || (pos.byte == r.start + r.text.len() && r.ends_line))
            })?;
            let r = &tree.runs[i];
            let mut at = r.start;
            let mut chars = 0;
            for l in &r.char_lengths {
                if at >= pos.byte {
                    break;
                }
                at += *l as usize;
                chars += 1;
            }
            Some((i, chars))
        };
        tree.focus = find(&tree, sel.head);
        tree.anchor = find(&tree, sel.anchor).or(tree.focus);
        tree
    }

    /// Document position of a character index of a run, as assistive
    /// technology counts characters.
    pub fn a11y_position(run: &A11yLine, character: usize) -> Pos {
        Pos::new(
            run.line,
            run.start
                + run
                    .char_lengths
                    .iter()
                    .take(character)
                    .map(|l| *l as usize)
                    .sum::<usize>(),
        )
    }
}

/// `Some(true)` for a strong right-to-left character, `Some(false)` for a
/// strong left-to-right one.
fn strong(c: char) -> Option<bool> {
    use unicode_bidi::BidiClass::*;
    match unicode_bidi::bidi_class(c) {
        L => Some(false),
        R | AL => Some(true),
        _ => None,
    }
}

/// Script of a character (UAX #24), without a table search for ASCII.
fn script_of(c: char) -> icu_properties::props::Script {
    use icu_properties::props::Script;
    if c.is_ascii() {
        return if c.is_ascii_alphabetic() {
            Script::Latin
        } else {
            Script::Common
        };
    }
    icu_properties::CodePointMapData::<Script>::new().get(c)
}

/// Whether a character has a script of its own: text without one takes
/// the script of the text before it when it is shaped (or of the first
/// text after it, at the start).
fn has_script(c: char) -> bool {
    use icu_properties::props::Script;
    !matches!(
        script_of(c),
        Script::Common | Script::Inherited | Script::Unknown
    )
}

/// Make the text after a piece's prefix shape in the script it has in the
/// whole line: `carrier` is the line's last character with a script of its
/// own before that point (or its first). The prefix's stand-ins have
/// scripts of their own (Latin, Hebrew, Arabic), so where the last of them
/// differs the carrier is written after them, in an isolate, which the
/// bidi algorithm treats as one neutral character: before a trailing
/// number (which has no script), so that a separator or terminator after
/// the number still joins it (W4, W5); after an Arabic-Indic one, which
/// has the Arabic script.
fn carry_script(prefix: &mut String, carrier: char) {
    let want = script_of(carrier);
    if prefix.chars().rev().find(|&c| has_script(c)).map(script_of) == Some(want) {
        return;
    }
    let at = if prefix.ends_with('0') {
        prefix.len() - 1
    } else {
        prefix.len()
    };
    let mut isolate = String::with_capacity(8);
    isolate.push(LRI);
    isolate.push(carrier);
    isolate.push(PDI);
    prefix.insert_str(at, &isolate);
}

/// Bidi class, without a table search for ASCII (most of a long line of
/// code). Of ASCII punctuation only what this module tells apart is kept:
/// brackets are other neutrals, the rest white space.
fn class_of(c: char) -> unicode_bidi::BidiClass {
    use unicode_bidi::BidiClass::*;
    match c {
        'a'..='z' | 'A'..='Z' => L,
        '0'..='9' => EN,
        '(' | ')' | '[' | ']' | '{' | '}' => ON,
        _ if c.is_ascii() => WS,
        _ => unicode_bidi::bidi_class(c),
    }
}

/// A character of the same bidi class standing in for a strong character
/// or a number.
fn stand_in(c: char) -> Option<char> {
    use unicode_bidi::BidiClass::*;
    match unicode_bidi::bidi_class(c) {
        L => Some('a'),
        R => Some('\u{05D0}'),
        AL => Some('\u{0627}'),
        EN => Some('0'),
        AN => Some('\u{0660}'),
        _ => None,
    }
}

#[derive(Debug)]
struct LineInfo {
    rtl: bool,
    /// Where the text that decided `rtl` ends (`usize::MAX`: no character
    /// decided it, so any new text may).
    rtl_from: usize,
    /// The line's first character with a script of its own, once looked
    /// for, and where it ends (`usize::MAX`: there is none): text before
    /// it is shaped in its script.
    first_script: Option<(Option<char>, usize)>,
    /// Scan states every piece's length from the line start.
    marks: Vec<(usize, Scan)>,
}

impl LineInfo {
    /// Keep only what follows from the line's first `to` bytes, all that is
    /// left of the text it was made from. False when nothing does.
    fn cut(&mut self, to: usize) -> bool {
        if self.rtl_from > to {
            return false;
        }
        if self.first_script.is_some_and(|(_, from)| from > to) {
            self.first_script = None;
        }
        let good = self
            .marks
            .iter()
            .take_while(|(at, scan)| *at <= to && scan.ahead <= to)
            .count();
        self.marks.truncate(good);
        good > 0
    }
}

const LRE: char = '\u{202A}';
const RLE: char = '\u{202B}';
const PDF: char = '\u{202C}';
const LRO: char = '\u{202D}';
const RLO: char = '\u{202E}';
const LRI: char = '\u{2066}';
const RLI: char = '\u{2067}';
const FSI: char = '\u{2068}';
const PDI: char = '\u{2069}';

fn is_isolate(c: char) -> bool {
    matches!(c, LRI | RLI | FSI)
}

/// What a long line has open at a point (UAX #9, rules X1 to X8, reduced to
/// what a piece needs to be laid out as in the whole line), the context
/// that resolves the piece's neutral characters, numbers and brackets
/// (W2, W7, N0, N1 and N2), and the number of characters since the last
/// tab (for tab stops).
#[derive(Debug, Clone, Default)]
struct Scan {
    /// Whether the paragraph runs right to left.
    base_rtl: bool,
    /// Open embeddings, overrides and isolates, outermost first. An isolate
    /// opened by U+2068 is replaced by U+2066 or U+2067 once its first
    /// strong character is known.
    stack: Vec<char>,
    overflow_isolates: usize,
    overflow_embeddings: usize,
    /// Characters since the last tab or the line start.
    col: usize,
    /// Per level (the paragraph's, then each open entry of `stack`): the
    /// part of its isolating run sequence that later text depends on.
    seqs: Vec<Seq>,
    /// The last character with a script of its own (not Common or
    /// Inherited): text without one, such as punctuation, digits and
    /// spaces, is shaped in that script (see [`carry_script`]).
    script: Option<char>,
    /// Characters kept by the bidi algorithm (all but those X9 removes)
    /// so far, the level of the last of them, and the count when each
    /// entry of `stack` opened: an embedding that kept none leaves the
    /// level run around it whole (X10).
    kept: usize,
    last_level: u8,
    opened_at: Vec<usize>,
    /// How far text after this point was read to settle an isolate opened
    /// by U+2068 (see [`resolve_fsi`]); 0 when none was.
    ahead: usize,
}

/// What text after a point depends on in an isolating run sequence: the
/// brackets still open (at most 63, as UAX #9 BD16 pairs), whether strong
/// characters of each direction follow each of them, and the last strong
/// character and number.
#[derive(Debug, Clone, Default)]
struct Seq {
    /// The first segment is the text before any open bracket.
    segs: Vec<Seg>,
    /// More than 63 brackets were open: no more pairs in this sequence.
    overflow: bool,
    /// Last strong character of the sequence (for W2 and W7).
    strong: Option<char>,
    /// The sequence began at an opened entry and has had no strong
    /// character or resolved pair yet: its start stand-in is written from
    /// the entry's level when the prefix is written, since an isolate
    /// opened by U+2068 may be decided after it opened.
    open_start: bool,
}

#[derive(Debug, Clone, Default)]
struct Seg {
    /// The opening bracket as written, and as paired.
    raw: char,
    opening: char,
    /// Strong characters of each direction since the bracket.
    l: bool,
    r: bool,
    /// Stand-in of the last strong character (or resolved bracket pair)
    /// in the segment, and of a number after it.
    unit: Option<char>,
    num: Option<char>,
    /// The unit is a resolved bracket pair, not a strong character.
    pair: bool,
}

const MAX_BRACKETS: usize = 63;
const STAND_L: char = 'a';
const STAND_R: char = '\u{05D0}';
const STAND_AL: char = '\u{0627}';
/// An overridden neutral: takes the override's direction (X6) and is
/// neither a bracket nor strong, so it cannot decide an isolate (P2).
const STAND_ON: char = '!';
/// Marks a European number whose last strong character runs right to
/// left (not Arabic): written as that character's stand-in and a digit, so
/// that the digit stays a European number (W2) wherever the number is
/// written, even after a bracket pair resolved the other way (N0 comes
/// after the W rules).
const EN_AFTER_R: char = '\u{E000}';

impl Seq {
    /// A sequence whose start (sos, X10) runs in this direction: written
    /// as a strong stand-in, which acts the same for what follows.
    fn starting(rtl: bool) -> Self {
        let s = if rtl { STAND_R } else { STAND_L };
        Self {
            segs: vec![Seg {
                unit: Some(s),
                ..Seg::default()
            }],
            overflow: false,
            strong: Some(s),
            open_start: false,
        }
    }

    /// The sequence of an entry just opened: starts in the entry's
    /// direction, which is settled when the prefix is written.
    fn opened(rtl: bool) -> Self {
        Self {
            open_start: true,
            ..Self::starting(rtl)
        }
    }

    fn top(&mut self) -> &mut Seg {
        if self.segs.is_empty() {
            self.segs.push(Seg::default());
        }
        let n = self.segs.len();
        &mut self.segs[n - 1]
    }

    /// Direction of the strong character, number or resolved pair nearest
    /// before the end (numbers count as right to left, N0 and N1).
    fn context(&self) -> Option<bool> {
        let seg = self
            .segs
            .iter()
            .rev()
            .find(|s| s.unit.is_some() || s.num.is_some())?;
        if seg.num.is_some() {
            return Some(true);
        }
        seg.unit.and_then(strong)
    }

    fn char(&mut self, c: char, class: unicode_bidi::BidiClass, rtl_level: bool) {
        use unicode_bidi::BidiClass::*;
        match class {
            L | R | AL => {
                // By class: an overridden character stands for its override.
                let s = match class {
                    L => STAND_L,
                    R => STAND_R,
                    _ => STAND_AL,
                };
                self.strong = Some(s);
                self.open_start = false;
                let top = self.top();
                if class == L {
                    top.l = true;
                } else {
                    top.r = true;
                }
                top.unit = Some(s);
                top.pair = false;
                top.num = None;
            }
            EN if self.open_start && self.segs.len() == 1 => {
                // Before any strong character of an opened entry: the
                // number is written as itself after the start stand-in,
                // which the bidi algorithm then resolves as here (W2, W7).
                let top = self.top();
                top.num = Some('0');
            }
            EN | AN => {
                // W2 and W7 resolved here, so that the stand-in means the
                // same wherever it is written: a European number after a
                // left-to-right character (or at the start of a sequence
                // that starts left to right) counts as one; any other
                // number counts as right to left for what follows (N1),
                // written as an Arabic number.
                let ltr = class == EN
                    && (self.strong == Some(STAND_L) || (self.strong.is_none() && !rtl_level));
                // A European number after a right-to-left letter stays a
                // European number (W2 changes it only after an Arabic
                // letter): written as one, it joins a separator or
                // terminator after it as the line's number does (W4, W5).
                let arabic = class == AN || self.strong == Some(STAND_AL);
                let top = self.top();
                if ltr {
                    top.l = true;
                    top.unit = Some(STAND_L);
                    top.pair = false;
                    top.num = None;
                } else {
                    top.r = true;
                    top.num = Some(if arabic { '\u{0660}' } else { EN_AFTER_R });
                }
            }
            ON if !self.overflow => {
                let Some(b) = unicode_bidi::HardcodedBidiData.bidi_matched_opening_bracket(c)
                else {
                    return;
                };
                if b.is_open {
                    if self.segs.len() > MAX_BRACKETS {
                        self.overflow = true;
                        return;
                    }
                    self.top();
                    self.segs.push(Seg {
                        raw: c,
                        opening: b.opening,
                        ..Seg::default()
                    });
                } else if let Some(j) = self
                    .segs
                    .iter()
                    .skip(1)
                    .rposition(|s| s.opening == b.opening)
                {
                    let j = j + 1;
                    let (l, r) = self.segs[j..]
                        .iter()
                        .fold((false, false), |a, s| (a.0 || s.l, a.1 || s.r));
                    self.segs.truncate(j);
                    let before = self.context();
                    let top = self.top();
                    top.l |= l;
                    top.r |= r;
                    // N0: the pair takes the embedding direction if it
                    // encloses that direction, else the other direction
                    // when both it encloses and the context before it are
                    // of that direction.
                    let (e, o) = if rtl_level { (r, l) } else { (l, r) };
                    let dir = if e {
                        Some(rtl_level)
                    } else if o {
                        Some(if before == Some(!rtl_level) {
                            !rtl_level
                        } else {
                            rtl_level
                        })
                    } else {
                        None
                    };
                    if let Some(rtl) = dir {
                        top.unit = Some(if rtl { STAND_R } else { STAND_L });
                        top.pair = true;
                        top.num = None;
                        if self.segs.len() == 1 {
                            self.open_start = false;
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// Stand-ins in order: each open bracket followed by what it encloses.
    /// `level_rtl` is the direction of the entry's level, for a sequence
    /// that still starts as it opened.
    fn write(&self, out: &mut String, level_rtl: bool) {
        // The segment written last with a strong stand-in: its stand-ins
        // are ordered so that the last strong one written is of the class
        // of the sequence's last strong character, which W2 and W7 look
        // back to, while N0 and N1 look back to the unit, which may be a
        // resolved pair instead.
        let last = self
            .segs
            .iter()
            .enumerate()
            .rposition(|(i, s)| s.unit.is_some() || (i > 0 && (s.l || s.r)));
        let last_strong = self.strong.filter(|&s| strong(s).is_some());
        for (i, s) in self.segs.iter().enumerate() {
            if i == 0 && self.open_start {
                out.push(if level_rtl { STAND_R } else { STAND_L });
                write_num(out, s.num);
                continue;
            }
            let fix = (last == Some(i)).then_some(last_strong).flatten();
            if i > 0 {
                out.push(s.raw);
                // The right-to-left stand-in is the last strong character
                // when that is one (an Arabic letter stays one, W2).
                let r = match fix {
                    Some(STAND_AL) => STAND_AL,
                    _ => STAND_R,
                };
                let l_last = fix == Some(STAND_L);
                if s.r && l_last {
                    out.push(r);
                }
                if s.l {
                    out.push(STAND_L);
                }
                if s.r && !l_last {
                    out.push(r);
                }
            }
            match (s.unit, fix) {
                (Some(u), Some(f)) if strong(u) == strong(f) => out.push(f),
                (Some(u), Some(f)) if s.pair => write_pair(out, u, f, level_rtl),
                (u, _) => out.extend(u),
            }
            write_num(out, s.num);
        }
    }
}

/// A bracket pair resolved in the direction of `unit` (N0), after a
/// last strong character `last` of the other direction, written so that
/// what follows sees the pair for N1 and `last` for W2 and W7.
fn write_pair(out: &mut String, unit: char, last: char, level_rtl: bool) {
    if strong(unit) == Some(true) {
        // Right to left: a pair enclosing an Arabic number counts as
        // enclosing a right-to-left character (N0), and a number before
        // it makes the context before it right to left too (N0 c), at
        // either level; neither is a strong character.
        out.push(last);
        out.push_str("\u{0660}(\u{0660})");
    } else if !level_rtl {
        // Left to right, at a left-to-right level: a pair enclosing a
        // character of the level's direction resolves so (N0 b), with
        // `last` after it inside.
        out.extend(['(', STAND_L, last, ')']);
    } else {
        // A pair resolves left to right at a right-to-left level only
        // after and around left-to-right text, so the last strong
        // character is left to right too (handled by the caller).
        out.push(unit);
    }
}

fn write_num(out: &mut String, num: Option<char>) {
    match num {
        Some(EN_AFTER_R) => {
            out.push(STAND_R);
            out.push('0');
        }
        Some(c) => out.push(c),
        None => {}
    }
}

impl Scan {
    fn new(base_rtl: bool) -> Self {
        Self {
            base_rtl,
            ..Self::default()
        }
    }

    fn advance(&mut self, text: &str, _tab: usize) {
        let mut rest = text.chars();
        while let Some(c) = rest.next() {
            self.col = if c == '\t' { 0 } else { self.col + 1 };
            if c.is_ascii_alphabetic() || (!c.is_ascii() && has_script(c)) {
                self.script = Some(c);
            }
            self.step(c);
            if !c.is_ascii_alphabetic() {
                continue;
            }
            // More letters of the same word change only the counts: most of
            // a long line is read here.
            let word = rest.as_str().as_bytes();
            let more = word
                .iter()
                .position(|b| !b.is_ascii_alphabetic())
                .unwrap_or(word.len());
            if more > 0 {
                self.col += more;
                self.kept += more;
                // The first letter may have decided an isolate.
                self.last_level = self.level();
                self.script = Some(char::from(word[more - 1]));
                rest = rest.as_str()[more..].chars();
            }
        }
    }

    /// Embedding level of the innermost open entry.
    fn level(&self) -> u8 {
        let mut level = u8::from(self.base_rtl);
        for &c in &self.stack {
            level = next_level(level, matches!(c, RLE | RLO | RLI));
        }
        level
    }

    fn push(&mut self, c: char) -> bool {
        let next = next_level(self.level(), matches!(c, RLE | RLO | RLI));
        if next as usize <= MAX_DEPTH
            && self.overflow_isolates == 0
            && self.overflow_embeddings == 0
        {
            self.stack.push(c);
            self.opened_at.push(self.kept);
            self.seqs.resize(self.stack.len() + 1, Seq::default());
            self.seqs[self.stack.len()] = Seq::opened(next % 2 == 1);
            true
        } else {
            false
        }
    }

    fn pop_to(&mut self, len: usize) {
        self.stack.truncate(len);
        self.opened_at.truncate(len);
        self.seqs.truncate(len + 1);
    }

    fn step(&mut self, c: char) {
        match c {
            LRE | RLE | LRO | RLO => {
                if !self.push(c) && self.overflow_isolates == 0 {
                    self.overflow_embeddings += 1;
                }
            }
            PDF => {
                if self.overflow_isolates > 0 {
                } else if self.overflow_embeddings > 0 {
                    self.overflow_embeddings -= 1;
                } else if self.stack.last().is_some_and(|&t| !is_isolate(t)) {
                    let kept = self.opened_at.last().is_some_and(|&at| at < self.kept);
                    self.pop_to(self.stack.len() - 1);
                    // Text after an embedding that kept characters starts a
                    // new level run, and its start takes the direction of
                    // the higher of its level and the level of the last
                    // character before it (X10). An empty embedding
                    // leaves the run as it was.
                    if kept {
                        let n = self.stack.len();
                        let level = self.last_level.max(self.level());
                        self.seqs.resize(n + 1, Seq::default());
                        self.seqs[n] = Seq::starting(level % 2 == 1);
                    }
                }
            }
            LRI | RLI | FSI => {
                self.keep();
                // Under an override an isolate's initiator and its U+2069
                // take the override's direction (X5a to X5c, X6a).
                self.overridden(c);
                if !self.push(c) {
                    self.overflow_isolates += 1;
                }
            }
            PDI => {
                if self.overflow_isolates > 0 {
                    self.overflow_isolates -= 1;
                } else if let Some(i) = self.stack.iter().rposition(|&t| is_isolate(t)) {
                    self.overflow_embeddings = 0;
                    self.pop_to(i);
                }
                self.keep();
                self.overridden(c);
            }
            _ => {
                // The innermost entry decides: an embedding or isolate ends an
                // override (X2 to X5c).
                use unicode_bidi::BidiClass as B;
                let original = class_of(c);
                let removed = original == B::BN
                    || (c.is_ascii_control() && unicode_bidi::bidi_class(c) == B::BN);
                if !removed {
                    self.keep();
                }
                if matches!(original, B::L | B::R | B::AL) {
                    self.decide(original != B::L);
                }
                let class = match self.stack.last() {
                    Some(&LRO) => B::L,
                    Some(&RLO) => B::R,
                    _ => original,
                };
                // Other neutral characters change nothing kept here.
                if !matches!(class, B::L | B::R | B::AL | B::EN | B::AN | B::ON) {
                    return;
                }
                let rtl_level = matches!(class, B::EN | B::ON) && self.level() % 2 == 1;
                let n = self.stack.len();
                if self.seqs.len() != n + 1 {
                    self.seqs.resize(n + 1, Seq::default());
                }
                self.seqs[n].char(c, class, rtl_level);
            }
        }
    }

    /// Counts a character the bidi algorithm keeps, at the current level.
    fn keep(&mut self) {
        self.kept += 1;
        self.last_level = self.level();
    }

    fn overridden(&mut self, c: char) {
        let class = match self.stack.last() {
            Some(&LRO) => unicode_bidi::BidiClass::L,
            Some(&RLO) => unicode_bidi::BidiClass::R,
            _ => return,
        };
        let rtl_level = self.level() % 2 == 1;
        let n = self.stack.len();
        self.seqs.resize(n + 1, Seq::default());
        self.seqs[n].char(c, class, rtl_level);
    }

    /// A strong character decides the innermost isolate of undecided
    /// direction it belongs to (none if another isolate is open inside it).
    fn decide(&mut self, rtl: bool) {
        if let Some(i) = self.stack.iter().rposition(|&t| is_isolate(t))
            && self.stack[i] == FSI
        {
            self.stack[i] = if rtl { RLI } else { LRI };
        }
    }

    fn undecided(&self) -> bool {
        self.stack.contains(&FSI)
    }

    /// Whether nothing is open: no embedding, override, isolate or bracket.
    fn closed(&self) -> bool {
        self.stack.is_empty() && self.seqs.first().is_none_or(|s| s.segs.len() <= 1)
    }

    /// Text that opens, at the start of a piece, what is open at this
    /// point of the line, with stand-ins for the context its text depends
    /// on: the paragraph direction first.
    fn prefix(&self, rtl: bool) -> String {
        let mut out = String::from(if rtl { '\u{200F}' } else { '\u{200E}' });
        // Levels as written: an undecided U+2068 is written as U+2066.
        let mut level = u8::from(self.base_rtl);
        for k in 0..=self.stack.len() {
            if k > 0 {
                level = next_level(level, matches!(self.stack[k - 1], RLE | RLO | RLI));
            }
            if let Some(seq) = self.seqs.get(k) {
                seq.write(&mut out, level % 2 == 1);
            }
            if let Some(&c) = self.stack.get(k) {
                out.push(if c == FSI { LRI } else { c });
            }
        }
        out
    }
}

fn next_level(level: u8, rtl: bool) -> u8 {
    if rtl {
        (level + 1) | 1
    } else {
        (level + 2) & !1
    }
}

/// Decide the isolates opened by U+2068 that are still undecided at `at`
/// by looking ahead in the line (bounded by [`FSI_LOOKAHEAD`]); what is
/// still undecided after that counts as left to right.
fn resolve_fsi(src: &dyn Source, line: usize, at: usize, scan: &mut Scan) {
    if !scan.undecided() {
        return;
    }
    let len = src.line_len(line);
    let to = src.floor_boundary(line, (at + FSI_LOOKAHEAD).min(len));
    // Past the end by a character's length: text added at the end, or
    // another character at the border, changes what is read here.
    scan.ahead = scan.ahead.max(to + 4);
    let mut ahead = scan.clone();
    // Entries opened by U+2068 and not decided yet; an entry closed first
    // (its U+2069 came before a strong character) counts as left to right.
    let mut open: Vec<usize> = (0..scan.stack.len())
        .filter(|&i| scan.stack[i] == FSI)
        .collect();
    src.scan(line, at..to, &mut |_, text| {
        for c in text.chars() {
            ahead.step(c);
            open.retain(|&i| {
                if i >= ahead.stack.len() {
                    scan.stack[i] = LRI;
                    false
                } else if ahead.stack[i] != FSI {
                    scan.stack[i] = ahead.stack[i];
                    false
                } else {
                    true
                }
            });
            if open.is_empty() {
                return false;
            }
        }
        true
    });
    for i in open {
        scan.stack[i] = LRI;
    }
}

/// What the rest of the line means to the bidi algorithm at `at`, in a
/// few characters: every explicit direction control and paired bracket,
/// and after each (and at `at`) the first left-to-right character, the
/// first right-to-left one and the first number, as stand-ins of their
/// class. Neutral characters near the end of a piece are resolved by the
/// next strong character of their sequence (UAX #9, N1 and N2), which may
/// lie after the matching U+2069 of an isolate, far away; a bracket by
/// what it encloses up to its pair (N0); an isolate opened by U+2068 by
/// its first strong character. The walk ends once everything open at `at`
/// is closed and a strong character follows, after [`FSI_LOOKAHEAD`]
/// bytes, or after [`MAX_SUFFIX`] characters; beyond that, the end of the
/// line is assumed (stated limit).
fn suffix(src: &dyn Source, line: usize, at: usize, scan: &Scan) -> String {
    let len = src.line_len(line);
    let to = src.floor_boundary(line, (at + FSI_LOOKAHEAD).min(len));
    let mut out = String::new();
    let mut state = scan.clone();
    // Classes written since the last control or bracket: L, R, number,
    // overridden neutral.
    let mut seen = [false; 4];
    let mut count = 0;
    // An embedding or override just written, with nothing after it yet.
    // The characters it governs form a level run of their own even when
    // they are all neutral, and that run decides the end of the run
    // before it (X10: eos from the higher of the two levels); with the
    // control alone the run would vanish (X9 removes it), so the first
    // character after it that got no stand-in gets a neutral one.
    let mut opened = false;
    src.scan(line, at..to, &mut |_, text| {
        for c in text.chars() {
            let bracket = unicode_bidi::bidi_class(c) == unicode_bidi::BidiClass::ON
                && unicode_bidi::HardcodedBidiData
                    .bidi_matched_opening_bracket(c)
                    .is_some();
            state.step(c);
            // Under an override every character but a control takes the
            // override's direction (X6), white space and symbols too, so
            // a neutral still belongs to the override's run; boundary
            // neutrals (joiners) are removed instead (X9). Strong and
            // number characters keep their own class: an isolate's
            // direction is found from the original classes (P2).
            let neutral = unicode_bidi::bidi_class(c) != unicode_bidi::BidiClass::BN
                && matches!(state.stack.last(), Some(&LRO) | Some(&RLO));
            if bracket || matches!(c, LRE | RLE | PDF | LRO | RLO | LRI | RLI | FSI | PDI) {
                out.push(c);
                count += 1;
                seen = [false; 4];
                opened = matches!(c, LRE | RLE | LRO | RLO);
                if count >= MAX_SUFFIX {
                    return false;
                }
                continue;
            }
            let boundary = unicode_bidi::bidi_class(c) == unicode_bidi::BidiClass::BN;
            if let Some(s) = stand_in(c).or((neutral || (opened && !boundary)).then_some(STAND_ON))
            {
                opened = false;
                let k = match s {
                    STAND_L => 0,
                    '0' | '\u{0660}' => 2,
                    STAND_ON => 3,
                    _ => 1,
                };
                if !seen[k] {
                    seen[k] = true;
                    out.push(s);
                    count += 1;
                }
                if k < 2 && state.closed() {
                    return false;
                }
            }
            if count >= MAX_SUFFIX {
                return false;
            }
        }
        true
    });
    out
}

/// The paragraph rule (UAX #9, P2 and P3) over a whole line: the first
/// strong character outside isolates. The scan stops there.
fn paragraph_rtl(src: &dyn Source, line: usize) -> (bool, usize) {
    let mut depth = 0usize;
    let mut found = None;
    src.scan(line, 0..src.line_len(line), &mut |at, text| {
        for (i, c) in text.char_indices() {
            match c {
                LRI | RLI | FSI => depth += 1,
                PDI => depth = depth.saturating_sub(1),
                _ if depth == 0 => {
                    if let Some(rtl) = strong(c) {
                        found = Some((rtl, at + i + c.len_utf8()));
                        return false;
                    }
                }
                _ => {}
            }
        }
        true
    });
    found.unwrap_or((false, usize::MAX))
}

impl std::fmt::Debug for View {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("View")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("wrap", &self.wrap)
            .field("top", &self.top)
            .field("selections", &self.sels)
            .field("revision", &self.rev)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reading words at once leaves the state that reading every character
    /// alone leaves.
    #[test]
    fn a_scan_by_words_equals_a_scan_by_characters() {
        let parts = [
            "word",
            "x",
            "Two words",
            " ",
            "(",
            "]",
            "12",
            "a1b",
            "\t",
            "\u{1}",
            "אבג",
            "ابت",
            "\u{202B}",
            "\u{202C}",
            "\u{202D}",
            "\u{202E}",
            "\u{2066}",
            "\u{2067}",
            "\u{2068}",
            "\u{2069}",
            "中",
            "é",
            "_",
        ];
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        let mut random = |n: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 11) as usize % n
        };
        for round in 0..2_000 {
            let text: String = (0..1 + random(60))
                .map(|_| parts[random(parts.len())])
                .collect();
            let rtl = random(2) == 1;
            let (mut words, mut single) = (Scan::new(rtl), Scan::new(rtl));
            words.advance(&text, 4);
            for c in text.chars() {
                single.advance(c.encode_utf8(&mut [0; 4]), 4);
            }
            assert_eq!(
                format!("{words:?}"),
                format!("{single:?}"),
                "round {round}: {text:?}"
            );
        }
    }

    #[test]
    fn ascii_letters_are_the_only_ascii_with_a_script() {
        for c in '\0'..='\u{7F}' {
            assert_eq!(has_script(c), c.is_ascii_alphabetic(), "{c:?}");
        }
    }
}
