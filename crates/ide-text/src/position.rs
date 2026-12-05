//! Conversions between char offsets and line/column coordinate systems.
//!
//! All functions clamp out-of-range input instead of panicking: positions
//! received from language servers or stale UI state must never crash the
//! editor.

use ropey::Rope;

/// Zero-based line and column, where the column counts Unicode scalar values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct TextPosition {
    pub line: usize,
    pub column: usize,
}

impl TextPosition {
    pub const fn new(line: usize, column: usize) -> Self {
        Self { line, column }
    }
}

/// Zero-based line and column, where the column counts UTF-16 code units.
///
/// This is the default `PositionEncodingKind` of the Language Server Protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Utf16Position {
    pub line: u32,
    pub character: u32,
}

/// Zero-based line and column, where the column counts UTF-8 bytes.
///
/// This matches Tree-sitter's `Point`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct ByteTextPosition {
    pub line: usize,
    pub byte_column: usize,
}

/// Number of chars on `line`, excluding the trailing `\n`.
pub(crate) fn line_len_chars(rope: &Rope, line: usize) -> usize {
    if line >= rope.len_lines() {
        return 0;
    }
    let slice = rope.line(line);
    let len = slice.len_chars();
    if len > 0 && slice.char(len - 1) == '\n' {
        len - 1
    } else {
        len
    }
}

pub(crate) fn clamp_char(rope: &Rope, char_offset: usize) -> usize {
    char_offset.min(rope.len_chars())
}

pub(crate) fn char_to_position(rope: &Rope, char_offset: usize) -> TextPosition {
    let char_offset = clamp_char(rope, char_offset);
    let line = rope.char_to_line(char_offset);
    let column = char_offset - rope.line_to_char(line);
    TextPosition { line, column }
}

pub(crate) fn position_to_char(rope: &Rope, position: TextPosition) -> usize {
    let last_line = rope.len_lines().saturating_sub(1);
    let line = position.line.min(last_line);
    rope.line_to_char(line) + position.column.min(line_len_chars(rope, line))
}

pub(crate) fn char_to_utf16_position(rope: &Rope, char_offset: usize) -> Utf16Position {
    let char_offset = clamp_char(rope, char_offset);
    let line = rope.char_to_line(char_offset);
    let line_start = rope.line_to_char(line);
    let units = rope.char_to_utf16_cu(char_offset) - rope.char_to_utf16_cu(line_start);
    Utf16Position {
        line: saturating_u32(line),
        character: saturating_u32(units),
    }
}

pub(crate) fn utf16_position_to_char(rope: &Rope, position: Utf16Position) -> usize {
    let last_line = rope.len_lines().saturating_sub(1);
    let line = (position.line as usize).min(last_line);
    let line_start = rope.line_to_char(line);
    let line_end = line_start + line_len_chars(rope, line);
    let line_start_units = rope.char_to_utf16_cu(line_start);
    let line_end_units = rope.char_to_utf16_cu(line_end);
    let target_units = (line_start_units + position.character as usize).min(line_end_units);
    rope.utf16_cu_to_char(target_units)
}

/// Strict conversion for positions received from another process: `None`
/// if the line does not exist, the column is past the end of the line, or
/// the column falls inside a surrogate pair. Unlike
/// [`utf16_position_to_char`], nothing is clamped.
pub(crate) fn checked_utf16_position_to_char(
    rope: &Rope,
    position: Utf16Position,
) -> Option<usize> {
    let line = position.line as usize;
    // ropey counts a final empty line after a trailing newline, which LSP
    // also addresses, so `len_lines` is the exclusive bound.
    if line >= rope.len_lines() {
        return None;
    }
    let line_start = rope.line_to_char(line);
    let line_end = line_start + line_len_chars(rope, line);
    let line_start_units = rope.char_to_utf16_cu(line_start);
    let target = line_start_units.checked_add(position.character as usize)?;
    if target > rope.char_to_utf16_cu(line_end) {
        return None;
    }
    let char_idx = rope.utf16_cu_to_char(target);
    // Inside a surrogate pair, `utf16_cu_to_char` rounds down; detect it.
    (rope.char_to_utf16_cu(char_idx) == target).then_some(char_idx)
}

pub(crate) fn char_to_byte_position(rope: &Rope, char_offset: usize) -> ByteTextPosition {
    let char_offset = clamp_char(rope, char_offset);
    let line = rope.char_to_line(char_offset);
    let byte_column = rope.char_to_byte(char_offset) - rope.line_to_byte(line);
    ByteTextPosition { line, byte_column }
}

fn saturating_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multibyte_round_trips() {
        // 'é' = 2 UTF-8 bytes / 1 UTF-16 unit; '😀' = 4 bytes / 2 units; '中' = 3 bytes / 1 unit.
        let rope = Rope::from_str("aé😀\n中b");
        let emoji_end = 3; // a, é, 😀
        assert_eq!(char_to_position(&rope, emoji_end), TextPosition::new(0, 3));
        assert_eq!(
            char_to_utf16_position(&rope, emoji_end),
            Utf16Position {
                line: 0,
                character: 4
            }
        );
        assert_eq!(
            char_to_byte_position(&rope, emoji_end),
            ByteTextPosition {
                line: 0,
                byte_column: 7
            }
        );
        let b = 5; // after "aé😀\n中"
        assert_eq!(char_to_position(&rope, b), TextPosition::new(1, 1));
        assert_eq!(
            char_to_utf16_position(&rope, b),
            Utf16Position {
                line: 1,
                character: 1
            }
        );
        assert_eq!(
            utf16_position_to_char(
                &rope,
                Utf16Position {
                    line: 0,
                    character: 4
                }
            ),
            emoji_end
        );
        assert_eq!(position_to_char(&rope, TextPosition::new(1, 1)), b);
    }

    #[test]
    fn out_of_range_positions_clamp() {
        let rope = Rope::from_str("ab\ncd");
        assert_eq!(position_to_char(&rope, TextPosition::new(0, 99)), 2);
        assert_eq!(position_to_char(&rope, TextPosition::new(99, 0)), 3);
        assert_eq!(
            utf16_position_to_char(
                &rope,
                Utf16Position {
                    line: 0,
                    character: 99
                }
            ),
            2
        );
        assert_eq!(char_to_position(&rope, 99), TextPosition::new(1, 2));
    }

    #[test]
    fn utf16_offset_inside_surrogate_pair_does_not_split_char() {
        let rope = Rope::from_str("😀x");
        let char_idx = utf16_position_to_char(
            &rope,
            Utf16Position {
                line: 0,
                character: 1,
            },
        );
        assert!(char_idx <= 1);
    }

    #[test]
    fn checked_conversion_rejects_instead_of_clamping() {
        let rope = Rope::from_str("a😀b\nxy\n");
        let at = |line, character| {
            checked_utf16_position_to_char(&rope, Utf16Position { line, character })
        };
        assert_eq!(at(0, 0), Some(0));
        assert_eq!(at(0, 3), Some(2), "after the emoji");
        assert_eq!(at(0, 4), Some(3), "end of line");
        assert_eq!(at(0, 2), None, "inside the surrogate pair");
        assert_eq!(at(0, 5), None, "past the end of the line");
        assert_eq!(at(1, 2), Some(6));
        assert_eq!(at(2, 0), Some(7), "empty last line after a newline");
        assert_eq!(at(3, 0), None, "no such line");
        assert_eq!(at(0, u32::MAX), None);
    }

    #[test]
    fn empty_document_positions() {
        let rope = Rope::new();
        assert_eq!(char_to_position(&rope, 0), TextPosition::new(0, 0));
        assert_eq!(position_to_char(&rope, TextPosition::new(3, 3)), 0);
        assert_eq!(line_len_chars(&rope, 0), 0);
    }
}
