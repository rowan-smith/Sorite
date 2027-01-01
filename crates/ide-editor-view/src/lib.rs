//! Feasibility experiment (Stage B of `docs/docs/roadmap/frontend-feasibility.md`).
//!
//! A native editor view that owns no document. The shared core stays the
//! authority for text, transactions and undo; this crate keeps only bounded,
//! revision-aware caches: laid-out visible lines and a glyph atlas.
//!
//! The crate knows nothing about its host. It reads text through [`Source`],
//! turns input into [`Intent`]s for the host to apply to the core, and
//! produces a [`Scene`] of rectangles and textured quads in physical pixels.

mod atlas;
mod comments;
pub mod fonts;
mod layout;
mod lines;
pub mod raster;
pub mod specimen;
pub mod specimen_thread;
pub mod structure;
pub mod testing;
mod view;

pub use atlas::Atlas;
pub use comments::{CommentKind, CommentTokens, comment_op};
pub use layout::{Colors, LABEL_MAX_CHARS, LINE_HEIGHT, Label, Shared, Style};
pub use lines::{LineOp, line_op};
pub use view::{
    A11Y_BLOCK, A11Y_RUN_CHARS, A11yLimits, A11yLine, A11yTree, Action, Motion, PaintStats, View,
};

use std::ops::Range;

pub type Rgba = [u8; 4];

/// A position in the document: a line and a UTF-8 byte offset in that line
/// (the line terminator is not part of the line).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Pos {
    pub line: usize,
    pub byte: usize,
}

impl Pos {
    pub const fn new(line: usize, byte: usize) -> Self {
        Self { line, byte }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Sel {
    pub anchor: Pos,
    pub head: Pos,
    /// The caret belongs to the text before `head`. It matters where one
    /// position has two places on screen: the end of a wrapped row, or the
    /// border between left-to-right and right-to-left text.
    pub upstream: bool,
}

impl Sel {
    pub const fn caret(at: Pos) -> Self {
        Self {
            anchor: at,
            head: at,
            upstream: false,
        }
    }
    pub const fn new(anchor: Pos, head: Pos) -> Self {
        Self {
            anchor,
            head,
            upstream: false,
        }
    }
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }
    pub fn start(&self) -> Pos {
        self.anchor.min(self.head)
    }
    pub fn end(&self) -> Pos {
        self.anchor.max(self.head)
    }
}

/// Text inserted in the display of a line without being in the document:
/// an inlay hint, a fold marker, inline completion text or IME pre-edit.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Inlay {
    pub at: usize,
    pub text: String,
    pub color: Rgba,
    /// The caret at `at` is drawn before the text (completions) and not
    /// after it (hints).
    pub caret_before: bool,
    pub underline: bool,
    /// A pill behind the text (inlay hints), slightly inside the row.
    pub background: Option<Rgba>,
    /// A sample of this colour in the room of the text (blanks), outlined
    /// in `color`; what is not opaque lies over a chequered ground.
    pub swatch: Option<Rgba>,
}

/// Styling of one line, in byte offsets of that line.
#[derive(Debug, Clone, Default)]
pub struct LineDeco {
    pub spans: Vec<(Range<usize>, Rgba)>,
    pub underlines: Vec<(Range<usize>, Rgba)>,
    /// Wavy underlines (diagnostics).
    pub squiggles: Vec<(Range<usize>, Rgba)>,
    /// Lines through the middle of the text (code that cannot run).
    pub strikes: Vec<(Range<usize>, Rgba)>,
    /// Tinted backgrounds behind the text (matches, highlights). Drawn
    /// under the selection.
    pub backgrounds: Vec<(Range<usize>, Rgba)>,
    pub inlays: Vec<Inlay>,
}

impl LineDeco {
    pub fn clear(&mut self) {
        self.spans.clear();
        self.underlines.clear();
        self.squiggles.clear();
        self.strikes.clear();
        self.backgrounds.clear();
        self.inlays.clear();
    }
}

/// A shape drawn in the gutter beside a line number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkShape {
    /// A filled disc (a breakpoint).
    Dot,
    /// A ring (a breakpoint that is not verified).
    Ring,
    /// A triangle pointing at the text (where the debugger is paused).
    Arrow,
    /// A diamond, filled (`true`) or outlined: an agent session's
    /// breakpoint, apart from the person's discs by shape.
    Diamond(bool),
    /// One character (a predicted step, a failure).
    Glyph(char),
    /// A fold marker: a chevron pointing down (`true`, open) or at the
    /// text (folded).
    Chevron(bool),
    /// A sample of a colour, outlined in this one.
    Swatch(Rgba),
    /// A ribbon with a notch at its lower end (a bookmark).
    Ribbon,
    /// A bar the line's full height (lines added or changed).
    Bar,
    /// A triangle on the line's bottom edge, or its top edge (`true`):
    /// lines were deleted there.
    Wedge(bool),
}

/// A gutter mark. `column` is the mark column, counted from the left
/// edge (see [`View::set_mark_columns`]), or [`EDGE_COLUMN`].
/// The mark column between the line numbers and the text (change marks).
pub const EDGE_COLUMN: u8 = u8::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mark {
    pub shape: MarkShape,
    pub color: Rgba,
    pub column: u8,
}

/// What belongs to a whole line rather than to a range of its text.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LineMarks {
    /// Tint across the whole width of the line, over the current line.
    pub background: Option<Rgba>,
    pub gutter: Vec<Mark>,
    /// Indentation guides on this line.
    pub guides: Option<Guides>,
    /// Guides a decoration provider placed on this line (Rainbow
    /// Indents), drawn instead of [`LineMarks::guides`] where present.
    pub placed_guides: Vec<PlacedGuide>,
    /// A note after the end of the line.
    pub note: Option<LineNote>,
}

/// Text after the end of a line that is not part of it: it takes no part in
/// layout, so it moves no caret and wraps nothing, and is cut where the view
/// ends. Without room for a few words it is left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineNote {
    pub text: String,
    pub color: Rgba,
}

/// One indentation guide at a display column, in its own colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlacedGuide {
    /// Display column (tabs expanded) of the guide's left edge.
    pub column: u32,
    /// Columns a band fills from `column`; 0 draws a thin line.
    pub band: u32,
    pub color: Rgba,
    /// The guide of the scope the caret is in: a line is drawn wider.
    pub active: bool,
}

/// Indentation guides of a line: a vertical line at the start of each of
/// `levels` indentation levels, `unit` columns apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Guides {
    pub levels: u8,
    pub unit: u8,
    pub color: Rgba,
}

/// What the view reads from the authoritative document. Every read is
/// bounded: a line count, a line length, or a byte range of one line.
pub trait Source {
    /// Changes whenever the text changes.
    fn revision(&self) -> u64;
    /// Tells this text from every other text of the process, or 0 when the
    /// source cannot: revisions are compared only within one text.
    fn text_id(&self) -> u64 {
        0
    }
    /// The position up to which the text is still that of `revision` of the
    /// same text, or `None` when unknown. What the view learnt from a long
    /// line's text before that position is kept instead of read again.
    fn first_change_since(&self, revision: u64) -> Option<Pos> {
        let _ = revision;
        None
    }
    fn len_lines(&self) -> usize;
    /// Length of a line in bytes, without its terminator.
    fn line_len(&self, line: usize) -> usize;
    /// The largest char boundary of the line that is `<= byte`.
    fn floor_boundary(&self, line: usize, byte: usize) -> usize;
    /// Append `range` of the line to `out`. Both ends are char boundaries.
    fn read(&self, line: usize, range: Range<usize>, out: &mut String);
    /// Styling that intersects `range` of the line.
    fn decorate(&self, line: usize, range: Range<usize>, out: &mut LineDeco);
    /// The terminator after `line` as it is in the text (`"\r\n"`, `"\n"`,
    /// ...), or `""` for the last line. Line operations move terminators
    /// rather than write new ones. The default is a line feed.
    fn line_break(&self, line: usize) -> &'static str {
        if line + 1 < self.len_lines() {
            "\n"
        } else {
            ""
        }
    }
    /// Line-wide tint and gutter marks of a visible line.
    fn marks(&self, line: usize, out: &mut LineMarks) {
        let _ = (line, out);
    }
    /// Visit `range` of the line in order, in pieces, each with its start
    /// in the line; `f` returns `false` to stop. Used for scans over a whole
    /// long line (paragraph direction, direction controls, tab columns) that
    /// copy nothing where the source can lend its text. The default reads
    /// 16 KiB at a time.
    fn scan(&self, line: usize, range: Range<usize>, f: &mut dyn FnMut(usize, &str) -> bool) {
        let mut text = String::new();
        let mut at = range.start;
        while at < range.end {
            let next = self.floor_boundary(line, (at + 16_384).min(range.end));
            let next = if next <= at { range.end } else { next };
            text.clear();
            self.read(line, at..next, &mut text);
            if !f(at, &text) {
                return;
            }
            at = next;
        }
    }
}

/// What a copy puts on the clipboard ([`View::copy`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clip {
    pub text: String,
    /// The whole lines of empty selections: pasting the same text inserts
    /// it above the caret's line.
    pub linewise: bool,
}

/// One replacement, in positions of the text before the edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub start: Pos,
    pub end: Pos,
    pub text: String,
}

/// What the user asked for. The host applies it to the core as one
/// transaction and then gives the view the selections of record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Intent {
    /// Typing at every selection: the core applies its own typing rules
    /// at each one (NF-R12), as one undo step. So do the commands below,
    /// up to `Indent`.
    Type(String),
    Paste(String),
    Newline,
    Backspace,
    Delete,
    DeleteWordBack,
    Indent,
    Undo,
    Redo,
    /// Computed replacements (paste, cut, drop of several pieces):
    /// ascending, non-overlapping changes. After the edit
    /// each caret sits at the end of its inserted text.
    Changes(Vec<Change>),
    /// A computed edit (line operations): ascending, non-overlapping
    /// changes, then exactly these selections (positions in the text after
    /// the changes, primary first). One undo step.
    Replace {
        changes: Vec<Change>,
        selections: Vec<Sel>,
    },
    /// Dragged text dropped: ascending, non-overlapping changes, then the
    /// inserted text of `changes[select]` selected.
    Drop {
        changes: Vec<Change>,
        select: usize,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub color: Rgba,
}

/// A glyph: a rectangle of the atlas drawn at a pixel position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quad {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub u: f32,
    pub v: f32,
    pub color: Rgba,
}

/// One frame of the view in physical pixels, origin at its top-left corner.
/// Draw order: `below`, `glyphs`, `above`, then `carets` when the caret is on.
#[derive(Debug, Default)]
pub struct Scene {
    pub below: Vec<Rect>,
    pub glyphs: Vec<Quad>,
    pub above: Vec<Rect>,
    pub carets: Vec<Rect>,
}

impl Scene {
    pub fn clear(&mut self) {
        self.below.clear();
        self.glyphs.clear();
        self.above.clear();
        self.carets.clear();
    }
}
