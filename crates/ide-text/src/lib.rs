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
//! are not yet a unit: caret movement steps over scalar values, so a combining
//! sequence takes several steps. That limitation is documented in the roadmap.
//!
//! Lines are separated by `\n` only. Documents loaded with CRLF endings are
//! normalised to `\n` in memory and converted back on save (see
//! [`LineEnding`]).

mod document;
mod editing;
mod history;
mod movement;
mod position;
mod selection;

pub use document::{
    AppliedChange, Document, DocumentError, Edit, LineEnding, MAX_DOCUMENT_BYTES, Revision,
    SaveMarker, TextEncoding, TextSnapshot,
};
pub use editing::EditCommand;
pub use history::EditGroupHint;
pub use movement::Movement;
pub use position::{ByteTextPosition, TextPosition, Utf16Position};
pub use ropey::Rope;
pub use selection::Selection;
