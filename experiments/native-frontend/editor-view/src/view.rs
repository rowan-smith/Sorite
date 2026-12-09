//! One view of a document: scroll position, selections, input and painting.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use unicode_segmentation::UnicodeSegmentation;

use crate::layout::{Laid, Shared};
use crate::{Change, Inlay, Intent, LineDeco, Pos, Quad, Rect, Scene, Sel, Source};

/// Lines longer than this are laid out in pieces of `PIECE` bytes, and only
/// the pieces in the viewport are read from the document.
const LONG: usize = 4096;
const PIECE: usize = 2048;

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
    Press { x: f32, y: f32, extend: bool, add: bool, clicks: u8 },
    Drag { x: f32, y: f32 },
    SelectAll,
    /// Add a caret on the next (`true`) or previous visible line.
    AddCaret(bool),
    /// Back to one caret.
    Collapse,
    Scroll { dx: f32, dy: f32 },
    /// IME pre-edit text; empty ends composition without a commit.
    Preedit(String),
    Commit(String),
    AcceptGhost,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PaintStats {
    pub lines: usize,
    pub pieces: usize,
    pub glyphs: usize,
    pub built: u64,
    pub hits: u64,
}

/// A visible line for assistive technology: characters are clusters.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct A11yLine {
    pub line: usize,
    pub y: f32,
    pub height: f32,
    pub text: String,
    pub char_lengths: Vec<u8>,
    pub char_positions: Vec<f32>,
    pub char_widths: Vec<f32>,
    pub word_starts: Vec<u8>,
    pub rtl: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct A11yTree {
    pub lines: Vec<A11yLine>,
    /// Selection ends as (index into `lines`, character index), when the
    /// end is on a visible line.
    pub anchor: Option<(usize, usize)>,
    pub focus: Option<(usize, usize)>,
    pub x: f32,
}

#[derive(Debug, Clone, Copy)]
struct Slot {
    line: usize,
    y: f32,
    h: f32,
}

pub struct View {
    width: f32,
    height: f32,
    wrap: bool,
    top: usize,
    top_px: f32,
    scroll_x: f32,
    sels: Vec<Sel>,
    goal_x: Option<f32>,
    /// Hidden line ranges, ascending and disjoint. The line before a range
    /// shows the fold marker.
    folds: Vec<Range<usize>>,
    ghost: Option<String>,
    preedit: Option<String>,
    slots: Vec<Slot>,
    max_w: f32,
    rev: u64,
    /// Width and rows of pieces of long lines laid out at this revision.
    dims: HashMap<(usize, usize), (f32, u32)>,
    gutter: f32,
    buf: String,
    deco: LineDeco,
    pub stats: PaintStats,
}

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
            sels: vec![Sel::default()],
            goal_x: None,
            folds: Vec::new(),
            ghost: None,
            preedit: None,
            slots: Vec::new(),
            max_w: 0.0,
            rev: u64::MAX,
            dims: HashMap::new(),
            gutter: 0.0,
            buf: String::new(),
            deco: LineDeco::default(),
            stats: PaintStats::default(),
        }
    }

    pub fn set_size(&mut self, width: f32, height: f32) {
        if (width, height) != (self.width, self.height) {
            self.width = width;
            self.height = height;
            self.dims.clear();
        }
    }

    pub fn set_wrap(&mut self, wrap: bool) {
        if wrap != self.wrap {
            self.wrap = wrap;
            self.scroll_x = 0.0;
            self.dims.clear();
        }
    }

    pub fn wrap(&self) -> bool {
        self.wrap
    }

    pub fn selections(&self) -> &[Sel] {
        &self.sels
    }

    /// Take the selections of record from the core. The first is primary.
    pub fn set_selections(&mut self, sels: Vec<Sel>) {
        self.sels = if sels.is_empty() { vec![Sel::default()] } else { sels };
        self.goal_x = None;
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
        if rev != self.rev {
            self.rev = rev;
            self.dims.clear();
        }
        let lines = src.len_lines().max(1);
        let digits = lines.to_string().len().max(3) as f32;
        let gutter = ((digits + 2.0) * sh.char_w).round();
        if gutter != self.gutter {
            self.gutter = gutter;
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
                p.byte = if p.byte >= len { len } else { src.floor_boundary(p.line, p.byte) };
            }
        }
    }

    fn pieces(src: &dyn Source, line: usize) -> usize {
        let len = src.line_len(line);
        if len <= LONG { 1 } else { len.div_ceil(PIECE) }
    }

    fn piece_of(src: &dyn Source, line: usize, byte: usize) -> usize {
        let n = Self::pieces(src, line);
        if n == 1 { 0 } else { (byte / PIECE).min(n - 1) }
    }

    fn lay(&mut self, sh: &mut Shared, src: &dyn Source, line: usize, piece: usize) -> Rc<Laid> {
        let len = src.line_len(line);
        let n = Self::pieces(src, line);
        let (a, b) = if n == 1 {
            (0, len)
        } else {
            (
                src.floor_boundary(line, piece * PIECE),
                if piece + 1 == n { len } else { src.floor_boundary(line, (piece + 1) * PIECE) },
            )
        };
        self.buf.clear();
        src.read(line, a..b, &mut self.buf);
        self.deco.clear();
        src.decorate(line, a..b, &mut self.deco);
        let head = self.sels[0].head;
        if head.line == line && Self::piece_of(src, line, head.byte) == piece {
            if let Some(p) = &self.preedit {
                self.deco.inlays.push(Inlay {
                    at: head.byte,
                    text: p.clone(),
                    color: sh.colors.fg,
                    caret_before: false,
                    underline: true,
                });
            } else if let Some(g) = &self.ghost
                && self.sels.len() == 1
                && self.sels[0].is_empty()
            {
                self.deco.inlays.push(Inlay {
                    at: head.byte,
                    text: g.lines().next().unwrap_or("").to_owned(),
                    color: sh.colors.hint,
                    caret_before: true,
                    underline: false,
                });
            }
        }
        if piece + 1 == n && self.folds.iter().any(|r| r.start == line + 1) {
            self.deco.inlays.push(Inlay {
                at: len,
                text: " ⋯ ".into(),
                color: sh.colors.hint,
                caret_before: true,
                underline: false,
            });
        }
        self.deco.inlays.sort_by_key(|i| i.at);
        let laid = sh.lay(a, &self.buf, &self.deco, self.wrap_width(sh));
        if n > 1 {
            self.dims.insert((line, piece), (laid.width, laid.rows));
        }
        laid
    }

    /// Offset and size of every piece of a line: x, y, width, height. Pieces
    /// that were not laid out are estimated from their byte length.
    fn offsets(&mut self, sh: &mut Shared, src: &dyn Source, line: usize) -> Vec<(f32, f32, f32, f32)> {
        let n = Self::pieces(src, line);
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
        (0..n)
            .map(|i| {
                let (w, rows) = self.dims.get(&(line, i)).copied().unwrap_or_else(|| {
                    let bytes = if i + 1 == n { len - i * PIECE } else { PIECE };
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
            .collect()
    }

    fn line_height(&mut self, sh: &mut Shared, src: &dyn Source, line: usize) -> f32 {
        if !self.wrap {
            return sh.style.row_h;
        }
        self.offsets(sh, src, line).iter().map(|o| o.3).sum()
    }

    /// Caret of a position in line coordinates: x, top, height.
    fn caret_xy(&mut self, sh: &mut Shared, src: &dyn Source, pos: Pos, up: bool) -> (f32, f32, f32) {
        let piece = Self::piece_of(src, pos.line, pos.byte);
        let laid = self.lay(sh, src, pos.line, piece);
        let (x, y, h) = laid.caret(pos.byte.saturating_sub(laid.base), up);
        let (ox, oy) = if Self::pieces(src, pos.line) == 1 {
            (0.0, 0.0)
        } else {
            let o = self.offsets(sh, src, pos.line)[piece];
            (o.0, o.1)
        };
        (x + ox, y + oy, h)
    }

    fn piece_at(&mut self, sh: &mut Shared, src: &dyn Source, line: usize, x: f32, y: f32) -> (usize, f32, f32) {
        let offs = self.offsets(sh, src, line);
        let i = if offs.len() == 1 {
            0
        } else if self.wrap {
            offs.iter().position(|o| y < o.1 + o.3).unwrap_or(offs.len() - 1)
        } else {
            offs.iter().position(|o| x < o.0 + o.2).unwrap_or(offs.len() - 1)
        };
        (i, x - offs[i].0, y - offs[i].1)
    }

    /// Byte of a line nearest to a point in line coordinates.
    fn hit_line(&mut self, sh: &mut Shared, src: &dyn Source, line: usize, x: f32, y: f32) -> (Pos, bool) {
        let (piece, x, y) = self.piece_at(sh, src, line, x, y);
        let laid = self.lay(sh, src, line, piece);
        let (at, up) = laid.hit(x, y);
        (Pos::new(line, laid.base + at), up)
    }

    fn step(&mut self, sh: &mut Shared, src: &dyn Source, pos: Pos, up: bool, forward: bool, word: bool) -> (Pos, bool) {
        let mut piece = Self::piece_of(src, pos.line, pos.byte);
        loop {
            let laid = self.lay(sh, src, pos.line, piece);
            if pos.byte >= laid.base
                && let Some((at, up)) = laid.step(pos.byte - laid.base, up, forward, word)
            {
                return (Pos::new(pos.line, laid.base + at), up);
            }
            // The edge of a piece of a long line: carry on in its neighbour.
            if forward && piece + 1 < Self::pieces(src, pos.line) {
                piece += 1;
            } else if !forward && piece > 0 && pos.byte > 0 {
                piece -= 1;
            } else {
                break;
            }
            let laid = self.lay(sh, src, pos.line, piece);
            let edge = if forward { laid.base } else { laid.base + self.buf.len() };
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

    fn vertical(&mut self, sh: &mut Shared, src: &dyn Source, pos: Pos, up: bool, down: bool, goal: f32) -> (Pos, bool) {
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

    fn moved(&mut self, sh: &mut Shared, src: &dyn Source, pos: Pos, up: bool, motion: Motion, goal: f32) -> (Pos, bool) {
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
                Some(last) if s.start() < last.end() || s.start() == last.start() || (s.start() == last.end() && s.is_empty()) => {
                    let (a, b) = (last.start(), last.end().max(s.end()));
                    *last = if last.head < last.anchor { Sel::new(b, a) } else { Sel::new(a, b) };
                }
                _ => out.push(s),
            }
        }
        let at = out.iter().position(|s| s.start() <= primary.head && primary.head <= s.end()).unwrap_or(0);
        out.swap(0, at);
        self.sels = out;
    }

    fn view_to_pos(&mut self, sh: &mut Shared, src: &dyn Source, x: f32, y: f32) -> (Pos, bool, f32, f32) {
        let slot = self
            .slots
            .iter()
            .find(|s| y < s.y + s.h)
            .or(self.slots.last())
            .copied()
            .unwrap_or(Slot { line: self.top, y: 0.0, h: sh.style.row_h });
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
        let from = src.floor_boundary(pos.line, pos.byte.saturating_sub(64));
        self.buf.clear();
        src.read(pos.line, from..pos.byte, &mut self.buf);
        let last = self.buf.graphemes(true).next_back().map_or(1, str::len);
        Pos::new(pos.line, pos.byte - last)
    }

    fn grapheme_after(&mut self, src: &dyn Source, pos: Pos) -> Pos {
        let len = src.line_len(pos.line);
        if pos.byte >= len {
            return if pos.line + 1 < src.len_lines() { Pos::new(pos.line + 1, 0) } else { pos };
        }
        let to = src.floor_boundary(pos.line, (pos.byte + 64).min(len));
        let to = if to <= pos.byte { len } else { to };
        self.buf.clear();
        src.read(pos.line, pos.byte..to, &mut self.buf);
        let first = self.buf.graphemes(true).next().map_or(1, str::len);
        Pos::new(pos.line, pos.byte + first)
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
                _ => out.push(Change { start: a, end: b, text: text.to_owned() }),
            }
        }
        (!out.is_empty()).then_some(Intent::Changes(out))
    }

    /// Handle input. Motions and scrolling change the view; an edit is
    /// returned for the host to apply to the core.
    pub fn act(&mut self, sh: &mut Shared, src: &dyn Source, action: Action) -> Option<Intent> {
        self.sync(sh, src);
        let multi = self.sels.len() > 1;
        let intent = match action {
            Action::Text(t) | Action::Commit(t) => {
                self.preedit = None;
                if t.is_empty() {
                    None
                } else if multi {
                    self.changes(src, &t, None)
                } else {
                    Some(Intent::Type(t))
                }
            }
            Action::Paste(t) => {
                if multi {
                    self.changes(src, &t, None)
                } else {
                    Some(Intent::Paste(t))
                }
            }
            Action::Newline if multi => self.changes(src, "\n", None),
            Action::Newline => Some(Intent::Newline),
            Action::Backspace if multi => self.changes(src, "", Some(false)),
            Action::Backspace => Some(Intent::Backspace),
            Action::Delete if multi => self.changes(src, "", Some(true)),
            Action::Delete => Some(Intent::Delete),
            Action::DeleteWordBack => {
                self.sels.truncate(1);
                Some(Intent::DeleteWordBack)
            }
            Action::Tab if multi => self.changes(src, "\t", None),
            Action::Tab => Some(Intent::Indent),
            Action::Undo => Some(Intent::Undo),
            Action::Redo => Some(Intent::Redo),
            Action::AcceptGhost => self.ghost.take().map(Intent::Paste),
            Action::Preedit(t) => {
                self.preedit = (!t.is_empty()).then_some(t);
                None
            }
            Action::Move(motion, extend) => {
                let vertical = matches!(motion, Motion::Up | Motion::Down | Motion::PageUp | Motion::PageDown);
                let goal = match (vertical, self.goal_x) {
                    (true, Some(g)) => g,
                    (true, None) => self.caret_xy(sh, src, self.sels[0].head, self.sels[0].upstream).0,
                    _ => 0.0,
                };
                for i in 0..self.sels.len() {
                    let s = self.sels[i];
                    let (head, upstream) = if !extend && !s.is_empty() && matches!(motion, Motion::Left | Motion::Right) {
                        (if motion == Motion::Left { s.start() } else { s.end() }, false)
                    } else {
                        let g = if vertical && i > 0 { self.caret_xy(sh, src, s.head, s.upstream).0 } else { goal };
                        self.moved(sh, src, s.head, s.upstream, motion, g)
                    };
                    self.sels[i] = Sel { anchor: if extend { s.anchor } else { head }, head, upstream };
                }
                self.goal_x = vertical.then_some(goal);
                self.normalize();
                self.reveal(sh, src);
                None
            }
            Action::Press { x, y, extend, add, clicks } => {
                let (pos, upstream, lx, ly) = self.view_to_pos(sh, src, x, y);
                let mut sel = Sel { anchor: pos, head: pos, upstream };
                if clicks == 2 {
                    let (piece, px, py) = self.piece_at(sh, src, pos.line, lx, ly);
                    let laid = self.lay(sh, src, pos.line, piece);
                    let w = laid.word_at(px, py);
                    sel = Sel::new(Pos::new(pos.line, laid.base + w.start), Pos::new(pos.line, laid.base + w.end));
                } else if clicks >= 3 {
                    sel = Sel::new(Pos::new(pos.line, 0), Pos::new(pos.line, src.line_len(pos.line)));
                }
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
                let (pos, upstream, _, _) = self.view_to_pos(sh, src, x, y);
                self.sels[0].head = pos;
                self.sels[0].upstream = upstream;
                self.normalize();
                None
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
        if !self.wrap {
            let max = (self.max_w - self.text_width(sh) + sh.char_w * 4.0).max(self.scroll_x);
            self.scroll_x = (self.scroll_x + dx).clamp(0.0, max.max(0.0));
        }
        self.top_px += dy;
        self.settle(sh, src);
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
    pub fn caret_rect(&mut self, sh: &mut Shared, src: &dyn Source) -> Option<(f32, f32, f32, f32)> {
        let head = self.sels[0].head;
        let slot = *self.slots.iter().find(|s| s.line == head.line)?;
        // During composition the caret is after the pre-edit text.
        let (x, y, h) = self.caret_xy(sh, src, head, self.sels[0].upstream && self.preedit.is_none());
        Some((self.gutter + Self::pad(sh) - self.scroll_x + x, slot.y + y, 1.0, h))
    }

    /// Fraction of the document above the view and the fraction shown.
    pub fn scroll_fraction(&self, src: &dyn Source) -> (f32, f32) {
        let lines = src.len_lines().max(1) as f32;
        (self.top as f32 / lines, (self.slots.len() as f32 / lines).min(1.0))
    }

    pub fn paint(&mut self, sh: &mut Shared, src: &dyn Source, scene: &mut Scene) {
        sh.begin_frame();
        self.sync(sh, src);
        self.settle(sh, src);
        scene.clear();
        let (built, hits) = (sh.built, sh.hits);
        let mut stats = PaintStats::default();
        let row_h = sh.style.row_h;
        let pad = Self::pad(sh);
        let colors = sh.colors.clone();
        scene.below.push(Rect { x: 0.0, y: 0.0, w: self.width, h: self.height, color: colors.bg });
        self.slots.clear();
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
                        if oy + o.3 > 0.0 && oy < self.height && ox + o.2 > clip_l && ox < self.width {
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
            let h: f32 = if self.wrap { offs.iter().map(|o| o.3).sum() } else { row_h };
            self.slots.push(Slot { line, y, h });
            stats.lines += 1;
            if single_caret && self.sels[0].head.line == line {
                scene.below.push(Rect { x: 0.0, y, w: self.width, h, color: colors.current_line });
            }
            let n = offs.len();
            for (i, o) in offs.iter().enumerate() {
                let (ox, oy) = (text_x + o.0, y + o.1);
                if n > 1 && (oy + o.3 <= 0.0 || oy >= self.height || ox + o.2 <= clip_l || ox >= self.width) {
                    continue;
                }
                let laid = self.lay(sh, src, line, i);
                stats.pieces += 1;
                self.max_w = self.max_w.max(o.0 + laid.width);
                let (a, b) = (laid.base, laid.base + self.buf.len());
                for s in &sels {
                    let (ss, se) = (s.start(), s.end());
                    if !s.is_empty() && ss.line <= line && se.line >= line {
                        let from = if ss.line < line { a } else { ss.byte.clamp(a, b) };
                        let to = if se.line > line { b } else { se.byte.clamp(a, b) };
                        let mut right = ox;
                        laid.range_rects(from - a, to - a, |rx, ry, rw, rh| {
                            right = right.max(ox + rx + rw);
                            let x0 = (ox + rx).max(clip_l);
                            if ox + rx + rw > x0 {
                                scene.below.push(Rect { x: x0, y: oy + ry, w: ox + rx + rw - x0, h: rh, color: colors.selection });
                            }
                        });
                        // The line break is part of the selection.
                        if se.line > line && i + 1 == n && to == b {
                            let (cx, cy, ch) = laid.caret(b - a, false);
                            let x0 = (ox + cx).max(clip_l);
                            scene.below.push(Rect { x: x0, y: oy + cy, w: (sh.char_w * 0.6).round(), h: ch, color: colors.selection });
                        }
                    }
                    if s.head.line == line && Self::piece_of(src, line, s.head.byte) == i {
                        let (cx, cy, ch) = laid.caret(s.head.byte.saturating_sub(a), s.upstream && self.preedit.is_none());
                        if ox + cx >= clip_l {
                            scene.carets.push(Rect { x: ox + cx, y: oy + cy, w: caret_w, h: ch, color: colors.caret });
                        }
                    }
                }
                for g in &laid.glyphs {
                    let (gx, gy) = (ox + g.x, oy + g.y);
                    if gx < clip_l || gx >= self.width || gy >= self.height || gy + (g.slot.h as f32) <= 0.0 {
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
                        scene.above.push(Rect { x: x0, y: oy + uy, w: ox + ux + uw - x0, h: caret_w, color: *color });
                    }
                }
            }
            // Line number, right-aligned in the gutter.
            let number = (line + 1).to_string();
            self.deco.clear();
            self.deco.spans.push((0..number.len(), colors.gutter_fg));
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
            y += h;
            if y >= self.height {
                break;
            }
            match self.next_vis(line, src) {
                Some(l) => line = l,
                None => break,
            }
        }
        stats.glyphs = scene.glyphs.len();
        stats.built = sh.built - built;
        stats.hits = sh.hits - hits;
        self.stats = stats;
    }

    /// The visible text for assistive technology. Long lines expose their
    /// first piece only.
    pub fn a11y(&mut self, sh: &mut Shared, src: &dyn Source) -> A11yTree {
        let mut tree = A11yTree { x: self.gutter + Self::pad(sh) - self.scroll_x, ..Default::default() };
        let sel = self.sels[0];
        for (index, slot) in self.slots.clone().into_iter().enumerate() {
            let laid = self.lay(sh, src, slot.line, 0);
            let mut line = A11yLine {
                line: slot.line,
                y: slot.y,
                height: slot.h,
                text: laid.text.clone(),
                rtl: laid.is_rtl(),
                ..Default::default()
            };
            laid.clusters(|len, x, w, word| {
                if word {
                    line.word_starts.push(line.char_lengths.len().min(255) as u8);
                }
                line.char_lengths.push(len.min(255) as u8);
                line.char_positions.push(x);
                line.char_widths.push(w);
            });
            for (pos, out) in [(sel.anchor, &mut tree.anchor), (sel.head, &mut tree.focus)] {
                if pos.line == slot.line && Self::piece_of(src, pos.line, pos.byte) == 0 {
                    let disp = laid.to_disp(pos.byte);
                    let mut at = 0;
                    let mut chars = 0;
                    for len in &line.char_lengths {
                        if at >= disp {
                            break;
                        }
                        at += *len as usize;
                        chars += 1;
                    }
                    *out = Some((index, chars));
                }
            }
            tree.lines.push(line);
        }
        tree
    }
}
