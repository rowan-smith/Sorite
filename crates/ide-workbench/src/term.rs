//! A terminal screen as a document the editor view can show. The core's
//! terminal session owns the screen; this reads its rows. The same view
//! that draws source text draws the terminal, so glyphs, the atlas,
//! selection and the retained surface are shared.

use std::ops::Range;

pub use ide_core::terminals::{ScreenSnapshot, TermKey, TerminalId, key_bytes};
use ide_editor_view::{LineDeco, Source};

#[derive(Debug)]
pub struct TermSource<'a> {
    pub screen: &'a ScreenSnapshot,
    pub version: u64,
}

impl Source for TermSource<'_> {
    fn revision(&self) -> u64 {
        self.version
    }

    fn len_lines(&self) -> usize {
        self.screen.rows.len().max(1)
    }

    fn line_len(&self, line: usize) -> usize {
        self.screen.rows.get(line).map_or(0, String::len)
    }

    fn floor_boundary(&self, line: usize, byte: usize) -> usize {
        let Some(row) = self.screen.rows.get(line) else {
            return 0;
        };
        let mut b = byte.min(row.len());
        while !row.is_char_boundary(b) {
            b -= 1;
        }
        b
    }

    fn read(&self, line: usize, range: Range<usize>, out: &mut String) {
        if let Some(row) = self.screen.rows.get(line) {
            out.push_str(&row[range]);
        }
    }

    fn decorate(&self, _: usize, _: Range<usize>, _: &mut LineDeco) {}
}
