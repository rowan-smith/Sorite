//! UI-independent text editing engine.
//!
//! # Coordinate conventions
//!
//! Several coordinate systems meet in an editor. This crate keeps them
//! distinct and never converts between them implicitly:
//!
//! | Name | Unit | Used by |
//! |---|---|---|
//! | *char offset* (`usize`) | Unicode scalar values from the start of the document | canonical internal offset, selections, edits |
//! | *byte offset* (`usize`) | UTF-8 bytes from the start of the document | Tree-sitter, regex decorations |
//! | [`TextPosition`] | zero-based line + column in Unicode scalar values | UI, status bar (displayed one-based) |
//! | [`Utf16Position`] | zero-based line + column in UTF-16 code units | Language Server Protocol |
//!
//! Every API names its unit (`char_*`, `byte_*`, `utf16_*`). Grapheme clusters
//! are not an offset unit, but caret movement and single-character deletion
//! step over whole clusters (`*_grapheme_boundary`), so a combining sequence
//! or a ZWJ emoji is one step.
//!
//! Lines are separated by `\n` only. Documents loaded with CRLF endings are
//! normalised to `\n` in memory and converted back on save (see
//! [`LineEnding`]).

pub mod delimited;
mod document;
mod editing;
mod grapheme;
mod history;
mod indentation;
mod movement;
mod position;
mod selection;
pub mod unicode;

pub use document::{
    AppliedChange, Document, DocumentError, Edit, LARGE_DOCUMENT_BYTES, LARGE_DOCUMENT_LINES,
    LineEnding, MAX_DOCUMENT_BYTES, Revision, SaveMarker, TextEncoding, TextSnapshot,
    checked_utf16_offset_to_char, is_large_document,
};
pub use editing::{DETECT_INDENT_LINES, EditCommand, EditOptions, IndentUnit, detect_indent};
pub use history::{EditGroupHint, MAX_UNDO_BYTES};
pub use indentation::indentation;
pub use movement::Movement;
pub use position::{ByteTextPosition, TextPosition, Utf16Position};
pub use ropey::Rope;
pub use selection::{MAX_SELECTION_RANGES, Selection, SelectionSet};
