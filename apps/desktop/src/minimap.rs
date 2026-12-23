//! The minimap (P4-023, optional, off by default): a scaled overview of
//! the document beside the editor, with markers for problems, version
//! control changes, find matches and carets, the same marks the editor
//! draws. Click or drag to scroll. Nothing here runs while the setting is
//! off: the editor does not reserve the strip or call in.
//!
//! Each row is [`ROW`] points tall and stands for one line, or, when the
//! document has more lines than rows, for a run of lines sampled by its
//! first line; so a frame reads at most one line per row, whatever the
//! document's size.

use std::ops::Range;

use eframe::egui::{Color32, Painter, Pos2, Rect, Vec2};
use ide_core::text::Document;

/// The strip's width, in points.
pub const WIDTH: f32 = 72.0;
/// The height of one row, in points.
pub const ROW: f32 = 2.0;
/// Text columns the strip's width stands for.
const COLUMNS: usize = 120;
/// The editor must be this many strips wide to show it.
pub const MIN_EDITOR_STRIPS: f32 = 4.0;
/// Opacity of the text bars and of the caret marks.
pub const TEXT_ALPHA: f32 = 0.45;
pub const CARET_ALPHA: f32 = 0.6;
/// Markers of each kind drawn per frame.
pub const MAX_MARKERS: usize = 5000;

/// What the strip shows besides the text.
#[derive(Debug, Default)]
pub struct Marks {
    /// Problems: line and whether it is an error (else a warning).
    pub problems: Vec<(usize, bool)>,
    /// Version control changes: line ranges.
    pub changes: Vec<Range<usize>>,
    /// Find matches: lines.
    pub found: Vec<usize>,
    /// Caret lines.
    pub carets: Vec<usize>,
}

#[derive(Debug, Clone, Copy)]
pub struct Colors {
    pub background: Color32,
    pub text: Color32,
    pub viewport: Color32,
    pub error: Color32,
    pub warning: Color32,
    pub change: Color32,
    pub found: Color32,
    pub caret: Color32,
}

/// How lines map to rows: the number of rows and lines per row.
pub fn layout(lines: usize, height: f32) -> (usize, f32) {
    let lines = lines.max(1);
    let fit = (height / ROW).floor().max(1.0) as usize;
    let rows = lines.min(fit);
    (rows, lines as f32 / rows as f32)
}

/// The line a point at `y` in `rect` stands for.
pub fn line_at(rect: Rect, lines: usize, y: f32) -> usize {
    let (rows, per_row) = layout(lines, rect.height());
    let row = (((y - rect.min.y) / ROW).floor().max(0.0) as usize).min(rows - 1);
    ((row as f32 * per_row) as usize).min(lines.saturating_sub(1))
}

fn row_of(line: usize, per_row: f32) -> f32 {
    (line as f32 / per_row).floor()
}

/// Paint the strip; returns the number of text lines read.
pub fn paint(
    painter: &Painter,
    rect: Rect,
    text: &Document,
    visible: Range<usize>,
    marks: &Marks,
    colors: &Colors,
) -> usize {
    painter.rect_filled(rect, 0.0, colors.background);
    let rope = text.rope();
    let lines = rope.len_lines();
    let (rows, per_row) = layout(lines, rect.height());
    let scale = rect.width() / COLUMNS as f32;
    let y = |row: f32| rect.min.y + row * ROW;
    // The lines shown in the editor.
    let top = y(row_of(visible.start, per_row));
    let bottom = y(row_of(visible.end.max(visible.start + 1), per_row)).max(top + ROW);
    painter.rect_filled(
        Rect::from_min_max(Pos2::new(rect.min.x, top), Pos2::new(rect.max.x, bottom)),
        0.0,
        colors.viewport,
    );
    // Text: one bar per row, from the first non-blank column to the end.
    let mut read = 0;
    for row in 0..rows {
        let line = ((row as f32 * per_row) as usize).min(lines - 1);
        let slice = rope.line(line);
        read += 1;
        let mut indent = 0;
        let mut len = 0;
        for (i, c) in slice.chars().take(COLUMNS).enumerate() {
            match c {
                ' ' if len == 0 => indent = i + 1,
                '\t' if len == 0 => indent = (i / 4 + 1) * 4,
                '\n' | '\r' => break,
                _ => len = i + 1,
            }
        }
        if len > indent {
            let r = Rect::from_min_size(
                Pos2::new(rect.min.x + indent as f32 * scale, y(row as f32)),
                Vec2::new((len - indent) as f32 * scale, ROW * 0.6),
            );
            painter.rect_filled(r, 0.0, colors.text);
        }
    }
    // Markers: a short block at the right edge per line, by kind.
    let mark = |line: usize, x: f32, w: f32, color: Color32| {
        let r = Rect::from_min_size(
            Pos2::new(x, y(row_of(line, per_row))),
            Vec2::new(w, ROW.max(2.0)),
        );
        painter.rect_filled(r, 0.0, color);
    };
    let edge = rect.max.x;
    for range in marks.changes.iter().take(MAX_MARKERS) {
        let rows = (range.end.max(range.start + 1) - range.start).min(lines);
        for line in (range.start..range.start + rows).step_by(per_row.ceil().max(1.0) as usize) {
            mark(line, rect.min.x, 3.0, colors.change);
        }
    }
    for &line in marks.found.iter().take(MAX_MARKERS) {
        mark(line, edge - 12.0, 6.0, colors.found);
    }
    for &(line, error) in marks.problems.iter().take(MAX_MARKERS) {
        let color = if error { colors.error } else { colors.warning };
        mark(line, edge - 6.0, 6.0, color);
    }
    for &line in marks.carets.iter().take(MAX_MARKERS) {
        mark(line, rect.min.x, rect.width(), colors.caret);
    }
    read
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_sample_long_documents_and_points_map_back() {
        assert_eq!(layout(10, 400.0), (10, 1.0));
        let (rows, per) = layout(1_000_000, 400.0);
        assert_eq!(rows, 200, "one row per 2 points, never more");
        assert!((per - 5000.0).abs() < 0.01);
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(WIDTH, 400.0));
        assert_eq!(line_at(rect, 10, 0.0), 0);
        assert_eq!(line_at(rect, 10, 7.0), 3);
        assert_eq!(
            line_at(rect, 10, 399.0),
            9,
            "below the last row: the last line"
        );
        assert_eq!(line_at(rect, 1_000_000, 399.0), 995_000);
    }
}
