//! Grapheme cluster boundaries (extended, per Unicode UAX #29).
//!
//! A user-perceived character (`é` written as `e` + combining accent, a
//! flag, a family emoji joined with ZWJ) can span several scalar values.
//! Caret movement and single-character deletion step over whole clusters,
//! while offsets everywhere else stay in scalar values (char offsets).
//!
//! Boundaries are found with `GraphemeCursor` over the rope's chunks, so
//! the answer is exact without copying the line.

use ropey::RopeSlice;
use ropey::str_utils::byte_to_char_idx;
use unicode_segmentation::{GraphemeCursor, GraphemeIncomplete};

use crate::Document;

fn prev_boundary(slice: RopeSlice<'_>, char_idx: usize) -> usize {
    if char_idx == 0 {
        return 0;
    }
    let byte_idx = slice.char_to_byte(char_idx);
    let (mut chunk, mut chunk_byte, mut chunk_char, _) = slice.chunk_at_byte(byte_idx);
    let mut cursor = GraphemeCursor::new(byte_idx, slice.len_bytes(), true);
    loop {
        match cursor.prev_boundary(chunk, chunk_byte) {
            Ok(None) => return 0,
            Ok(Some(n)) => return chunk_char + byte_to_char_idx(chunk, n - chunk_byte),
            Err(GraphemeIncomplete::PrevChunk) => {
                let (c, b, ch, _) = slice.chunk_at_byte(chunk_byte - 1);
                (chunk, chunk_byte, chunk_char) = (c, b, ch);
            }
            Err(GraphemeIncomplete::PreContext(n)) => {
                let context = slice.chunk_at_byte(n - 1).0;
                cursor.provide_context(context, n - context.len());
            }
            // The cursor asks only for the above when moving backwards.
            Err(_) => return char_idx - 1,
        }
    }
}

fn next_boundary(slice: RopeSlice<'_>, char_idx: usize) -> usize {
    let len = slice.len_chars();
    if char_idx >= len {
        return len;
    }
    let byte_idx = slice.char_to_byte(char_idx);
    let (mut chunk, mut chunk_byte, mut chunk_char, _) = slice.chunk_at_byte(byte_idx);
    let mut cursor = GraphemeCursor::new(byte_idx, slice.len_bytes(), true);
    loop {
        match cursor.next_boundary(chunk, chunk_byte) {
            Ok(None) => return len,
            Ok(Some(n)) => return chunk_char + byte_to_char_idx(chunk, n - chunk_byte),
            Err(GraphemeIncomplete::NextChunk) => {
                chunk_byte += chunk.len();
                chunk_char += byte_to_char_idx(chunk, chunk.len());
                let (c, _, _, _) = slice.chunk_at_byte(chunk_byte);
                chunk = c;
            }
            Err(GraphemeIncomplete::PreContext(n)) => {
                let context = slice.chunk_at_byte(n - 1).0;
                cursor.provide_context(context, n - context.len());
            }
            Err(_) => return char_idx + 1,
        }
    }
}

impl Document {
    /// Char offset of the grapheme boundary before `char_offset`.
    pub fn prev_grapheme_boundary(&self, char_offset: usize) -> usize {
        prev_boundary(self.rope().slice(..), char_offset.min(self.len_chars()))
    }

    /// Char offset of the grapheme boundary after `char_offset`.
    pub fn next_grapheme_boundary(&self, char_offset: usize) -> usize {
        next_boundary(self.rope().slice(..), char_offset)
    }

    /// Whether `char_offset` lies between two grapheme clusters.
    pub fn is_grapheme_boundary(&self, char_offset: usize) -> bool {
        let offset = char_offset.min(self.len_chars());
        offset == 0
            || offset == self.len_chars()
            || self.next_grapheme_boundary(self.prev_grapheme_boundary(offset)) == offset
    }

    /// `char_offset` moved back to the start of the cluster containing it.
    pub fn snap_to_grapheme(&self, char_offset: usize) -> usize {
        let offset = char_offset.min(self.len_chars());
        if self.is_grapheme_boundary(offset) {
            offset
        } else {
            self.prev_grapheme_boundary(offset)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Boundaries walking forward and backward over `text`.
    fn walk(text: &str) -> (Vec<usize>, Vec<usize>) {
        let doc = Document::from_text(text);
        let mut forward = vec![0];
        let mut at = 0;
        while at < doc.len_chars() {
            at = doc.next_grapheme_boundary(at);
            forward.push(at);
        }
        let mut backward = vec![doc.len_chars()];
        let mut at = doc.len_chars();
        while at > 0 {
            at = doc.prev_grapheme_boundary(at);
            backward.push(at);
        }
        backward.reverse();
        (forward, backward)
    }

    #[test]
    fn combining_marks_emoji_flags_and_zwj_sequences_are_single_clusters() {
        // e + COMBINING ACUTE, thumbs up + skin tone, a flag (two regional
        // indicators), a family joined by ZWJ (7 scalars), then ASCII.
        let text = "e\u{301}👍🏽🇳🇿👨\u{200d}👩\u{200d}👧\u{200d}👦x";
        let (forward, backward) = walk(text);
        assert_eq!(forward, vec![0, 2, 4, 6, 13, 14]);
        assert_eq!(forward, backward);
    }

    #[test]
    fn cluster_boundaries_convert_exactly_to_bytes_and_utf16() {
        let doc = Document::from_text("x👨\u{200d}👩 e\u{301}!");
        // x | family (3 scalars: 4 + 3 + 4 bytes, 2 + 1 + 2 UTF-16 units) |
        // space | e + accent | !
        let boundaries = [0, 1, 4, 5, 7, 8];
        let bytes = [0, 1, 12, 13, 16, 17];
        let utf16 = [0, 1, 6, 7, 9, 10];
        for ((&c, &b), &u) in boundaries.iter().zip(&bytes).zip(&utf16) {
            assert!(doc.is_grapheme_boundary(c), "{c}");
            assert_eq!(doc.char_to_byte(c), b);
            assert_eq!(doc.byte_to_char(b), c);
            let pos = doc.char_to_utf16(c);
            assert_eq!(pos.character as usize, u);
            assert_eq!(doc.utf16_to_char(pos), c);
        }
    }

    #[test]
    fn line_breaks_and_plain_text_step_one_char() {
        let (forward, _) = walk("ab\ncd");
        assert_eq!(forward, vec![0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn snapping_and_boundary_checks() {
        let doc = Document::from_text("ae\u{301}b");
        assert!(doc.is_grapheme_boundary(1));
        assert!(!doc.is_grapheme_boundary(2));
        assert_eq!(doc.snap_to_grapheme(2), 1);
        assert_eq!(doc.snap_to_grapheme(99), 4);
    }

    #[test]
    fn clusters_spanning_rope_chunks_are_found() {
        // Long enough that the rope splits into several chunks; put a
        // cluster at every position modulo a small prime so some straddle
        // chunk boundaries.
        let mut text = String::new();
        let mut expected = vec![0];
        let mut chars = 0;
        for i in 0..4000 {
            if i % 7 == 0 {
                text.push_str("👨\u{200d}👩\u{200d}👧");
                chars += 5;
            } else {
                text.push('a');
                chars += 1;
            }
            expected.push(chars);
        }
        let (forward, backward) = walk(&text);
        assert_eq!(forward, expected);
        assert_eq!(backward, expected);
    }
}
