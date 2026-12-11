//! A terminal screen as a document the editor view can show. The core's
//! terminal session owns the screen; this reads its rows. The same view
//! that draws source text draws the terminal, so glyphs, the atlas,
//! selection and the retained surface are shared.

use std::ops::Range;

pub use ide_core::terminals::{ScreenSnapshot, TermKey, TerminalId, key_bytes};
use ide_editor_view::{LineDeco, Source};

use crate::model::terminal::Ansi;

#[derive(Debug)]
pub struct TermSource<'a> {
    pub screen: &'a ScreenSnapshot,
    pub version: u64,
    /// The colours of styled cells; `None` draws plain text.
    pub ansi: Option<&'a Ansi>,
    /// Blank cells shown after the text of a row (the row, how many), so
    /// that the cursor can stand past a prompt's trailing space.
    pub pad: Option<(usize, usize)>,
}

impl TermSource<'_> {
    fn padding(&self, line: usize) -> usize {
        match self.pad {
            Some((l, n)) if l == line => n,
            _ => 0,
        }
    }
}

impl Source for TermSource<'_> {
    fn revision(&self) -> u64 {
        self.version
    }

    fn len_lines(&self) -> usize {
        self.screen.rows.len().max(1)
    }

    fn line_len(&self, line: usize) -> usize {
        self.screen.rows.get(line).map_or(0, String::len) + self.padding(line)
    }

    fn floor_boundary(&self, line: usize, byte: usize) -> usize {
        let Some(row) = self.screen.rows.get(line) else {
            return 0;
        };
        if byte >= row.len() {
            return byte.min(row.len() + self.padding(line));
        }
        let mut b = byte;
        while !row.is_char_boundary(b) {
            b -= 1;
        }
        b
    }

    fn read(&self, line: usize, range: Range<usize>, out: &mut String) {
        if let Some(row) = self.screen.rows.get(line) {
            let end = range.end.min(row.len());
            if range.start < end {
                out.push_str(&row[range.start..end]);
            }
            let blanks = range.end - range.start.max(end);
            out.extend(std::iter::repeat_n(' ', blanks));
        }
    }

    fn decorate(&self, line: usize, range: Range<usize>, out: &mut LineDeco) {
        let (Some(ansi), Some(runs)) = (self.ansi, self.screen.styles.get(line)) else {
            return;
        };
        for run in runs {
            // Styled blank cells past the text (a background fill) have
            // no bytes to draw on.
            let start = run.bytes.start.max(range.start);
            let end = run.bytes.end.min(range.end);
            if start >= end {
                continue;
            }
            let drawn = ansi.draw(&run.style);
            if let Some(fg) = drawn.fg {
                out.spans.push((start..end, fg));
            }
            if let Some(bg) = drawn.bg {
                out.backgrounds.push((start..end, bg));
            }
            if drawn.underline {
                out.underlines
                    .push((start..end, drawn.fg.unwrap_or(ansi.fg)));
            }
        }
    }
}
