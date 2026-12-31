use std::collections::VecDeque;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};

use ropey::{Rope, RopeSlice};

use crate::history::{ChangeRecord, EditGroupHint, History, StateId};
use crate::position::{self, ByteTextPosition, TextPosition, Utf16Position};
use crate::{Selection, SelectionSet};

/// Files larger than this are refused rather than loaded into memory.
///
/// The limit protects interactive responsiveness and memory; large-file
/// streaming is a roadmap item.
pub const MAX_DOCUMENT_BYTES: usize = 64 * 1024 * 1024;

/// A document over this size is a *large document*: it opens and edits
/// normally, but features that would read or send the whole text are off
/// (see [`is_large_document`]).
pub const LARGE_DOCUMENT_BYTES: usize = 8 * 1024 * 1024;

/// A document with more lines than this is a large document too.
pub const LARGE_DOCUMENT_LINES: usize = 200_000;

/// Whether a document of `bytes` and `lines` is a large document.
pub fn is_large_document(bytes: usize, lines: usize) -> bool {
    bytes > LARGE_DOCUMENT_BYTES || lines > LARGE_DOCUMENT_LINES
}

/// Bytes inspected for NUL when classifying a file as binary.
const BINARY_SNIFF_BYTES: usize = 8 * 1024;

const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

/// Monotonic counter incremented by every change to the text, including undo
/// and redo. Consumers use it to reject stale results (for example LSP
/// diagnostics computed for an older version).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Revision(pub u64);

/// Line ending used when the document is written back to disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineEnding {
    #[default]
    Lf,
    Crlf,
}

impl LineEnding {
    pub fn label(self) -> &'static str {
        match self {
            LineEnding::Lf => "LF",
            LineEnding::Crlf => "CRLF",
        }
    }
}

/// On-disk encoding. Only UTF-8 is supported in the MVP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TextEncoding {
    /// Whether the file started with a UTF-8 byte-order mark.
    pub bom: bool,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum DocumentError {
    #[error("file is {size} bytes; files over {limit} bytes are not opened")]
    TooLarge { size: usize, limit: usize },
    #[error("file appears to be binary")]
    Binary,
    #[error("file is not valid UTF-8 (first invalid byte at offset {valid_up_to})")]
    NotUtf8 { valid_up_to: usize },
    #[error("edit range {start}..{end} is outside the document (length {len})")]
    InvalidRange {
        start: usize,
        end: usize,
        len: usize,
    },
}

/// A replacement of a char range with new text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    /// Char range in the document state at the moment the edit is applied.
    pub range: Range<usize>,
    pub text: String,
}

impl Edit {
    pub fn insert(at: usize, text: impl Into<String>) -> Self {
        Self {
            range: at..at,
            text: text.into(),
        }
    }

    pub fn delete(range: Range<usize>) -> Self {
        Self {
            range,
            text: String::new(),
        }
    }

    pub fn replace(range: Range<usize>, text: impl Into<String>) -> Self {
        Self {
            range,
            text: text.into(),
        }
    }
}

/// Description of one primitive change, in every coordinate system consumers
/// need. `start`/`old_end` positions refer to the document *before* the
/// change; `new_end` positions refer to the document *after* it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedChange {
    pub start_char: usize,
    pub old_end_char: usize,
    pub new_end_char: usize,
    pub start_byte: usize,
    pub old_end_byte: usize,
    pub new_end_byte: usize,
    pub start_position: ByteTextPosition,
    pub old_end_position: ByteTextPosition,
    pub new_end_position: ByteTextPosition,
    pub start_utf16: Utf16Position,
    pub old_end_utf16: Utf16Position,
    /// Absolute UTF-16 code-unit offsets of `start` and `old_end` in the
    /// document before the change (the coordinates of a WebView editor).
    pub start_utf16_offset: usize,
    pub old_end_utf16_offset: usize,
    pub inserted_text: String,
}

/// Text and file format captured by [`Document::snapshot`].
#[derive(Debug, Clone)]
pub struct TextSnapshot {
    pub rope: Rope,
    pub line_ending: LineEnding,
    pub bom: bool,
    pub revision: Revision,
}

impl TextSnapshot {
    /// The bytes a save writes: BOM and line endings restored.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.rope.len_bytes() + self.rope.len_lines());
        if self.bom {
            out.extend_from_slice(UTF8_BOM);
        }
        for chunk in self.rope.chunks() {
            match self.line_ending {
                LineEnding::Lf => out.extend_from_slice(chunk.as_bytes()),
                LineEnding::Crlf => {
                    for part in chunk.split_inclusive('\n') {
                        if let Some(line) = part.strip_suffix('\n') {
                            out.extend_from_slice(line.as_bytes());
                            out.extend_from_slice(b"\r\n");
                        } else {
                            out.extend_from_slice(part.as_bytes());
                        }
                    }
                }
            }
        }
        out
    }
}

/// Identifies the text captured by [`Document::begin_save`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SaveMarker {
    state: StateId,
    pub revision: Revision,
}

/// A text document: content, encoding metadata and undo history.
///
/// `Document` owns no file paths, widgets or language state. File IO lives in
/// `ide-core`; rendering lives in the desktop app.
#[derive(Debug)]
pub struct Document {
    rope: Rope,
    revision: Revision,
    line_ending: LineEnding,
    mixed_line_endings: bool,
    encoding: TextEncoding,
    history: History,
    saved_state: Option<StateId>,
    /// Tells this document from every other one of the process.
    id: u64,
    /// Where each of the last changes began, as byte offsets, newest last
    /// (at most [`KEPT_STARTS`]).
    starts: VecDeque<usize>,
}

/// How many changes [`Document::first_change_since`] can look back.
const KEPT_STARTS: usize = 64;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

impl Document {
    /// An empty, clean document.
    pub fn new() -> Self {
        Self {
            rope: Rope::new(),
            revision: Revision(0),
            line_ending: LineEnding::default(),
            mixed_line_endings: false,
            encoding: TextEncoding::default(),
            history: History::default(),
            saved_state: Some(0),
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            starts: VecDeque::new(),
        }
    }

    /// A clean document holding `text` (already `\n`-separated).
    pub fn from_text(text: &str) -> Self {
        let mut doc = Self::new();
        doc.rope = Rope::from_str(text);
        doc
    }

    /// Decode file bytes. Rejects binary, non-UTF-8 and oversized content.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, DocumentError> {
        let decoded = decode(bytes)?;
        let mut doc = Self::new();
        doc.rope = Rope::from_str(&decoded.text);
        doc.line_ending = decoded.line_ending;
        doc.mixed_line_endings = decoded.mixed;
        doc.encoding = decoded.encoding;
        Ok(doc)
    }

    /// Replace the whole content with freshly loaded bytes (reload from disk).
    /// History is cleared and the document becomes clean.
    pub fn reload_from_bytes(&mut self, bytes: &[u8]) -> Result<AppliedChange, DocumentError> {
        let decoded = decode(bytes)?;
        let end = self.rope.len_chars();
        let change = self.apply_primitive(0, end, &decoded.text);
        self.line_ending = decoded.line_ending;
        self.mixed_line_endings = decoded.mixed;
        self.encoding = decoded.encoding;
        self.history.clear();
        self.saved_state = Some(self.history.current_state());
        Ok(change)
    }

    /// Serialise for saving: restores the BOM and line endings.
    pub fn to_bytes(&self) -> Vec<u8> {
        self.snapshot().to_bytes()
    }

    /// An immutable copy of the text and its file format, cheap to take
    /// (the rope shares structure) and safe to serialise on another thread.
    pub fn snapshot(&self) -> TextSnapshot {
        TextSnapshot {
            rope: self.rope.clone(),
            line_ending: self.line_ending,
            bom: self.encoding.bom,
            revision: self.revision,
        }
    }

    /// Replace the whole content with a document decoded elsewhere (for
    /// example on a background thread). Like
    /// [`Document::reload_from_bytes`], history is cleared and the document
    /// becomes clean; the revision keeps increasing.
    pub fn reload_from(&mut self, fresh: Document) -> AppliedChange {
        let end = self.rope.len_chars();
        let start_position = position::char_to_byte_position(&self.rope, 0);
        let old_end_position = position::char_to_byte_position(&self.rope, end);
        let old_end_utf16 = position::char_to_utf16_position(&self.rope, end);
        let old_end_byte = self.rope.len_bytes();
        let old_end_utf16_offset = self.rope.len_utf16_cu();
        self.rope = fresh.rope;
        self.changed_from(0);
        self.line_ending = fresh.line_ending;
        self.mixed_line_endings = fresh.mixed_line_endings;
        self.encoding = fresh.encoding;
        self.history.clear();
        self.saved_state = Some(self.history.current_state());
        let new_end_char = self.rope.len_chars();
        AppliedChange {
            start_char: 0,
            old_end_char: end,
            new_end_char,
            start_byte: 0,
            old_end_byte,
            new_end_byte: self.rope.len_bytes(),
            start_position,
            old_end_position,
            new_end_position: position::char_to_byte_position(&self.rope, new_end_char),
            start_utf16: Utf16Position::default(),
            old_end_utf16,
            start_utf16_offset: 0,
            old_end_utf16_offset,
            inserted_text: self.rope.to_string(),
        }
    }

    pub fn rope(&self) -> &Rope {
        &self.rope
    }

    pub fn revision(&self) -> Revision {
        self.revision
    }

    /// Never 0, and different for every document of the process: revisions
    /// of two documents cannot be compared.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The new revision, and where its change began.
    fn changed_from(&mut self, start_byte: usize) {
        self.revision.0 += 1;
        if self.starts.len() == KEPT_STARTS {
            self.starts.pop_front();
        }
        self.starts.push_back(start_byte);
    }

    /// The byte offset up to which the text is still the text of
    /// `revision` of this document (its length when nothing changed), or
    /// `None` when that is no longer known.
    pub fn first_change_since(&self, revision: Revision) -> Option<usize> {
        let changes = usize::try_from(self.revision.0.checked_sub(revision.0)?).ok()?;
        let first = self.starts.len().checked_sub(changes)?;
        Some(
            self.starts
                .range(first..)
                .copied()
                .min()
                .unwrap_or(self.rope.len_bytes()),
        )
    }

    pub fn line_ending(&self) -> LineEnding {
        self.line_ending
    }

    pub fn set_line_ending(&mut self, line_ending: LineEnding) {
        if self.line_ending != line_ending {
            self.line_ending = line_ending;
            // Changing the on-disk representation makes the document dirty.
            self.saved_state = None;
        }
    }

    /// True if the file had both CRLF and LF endings; saving normalises them.
    pub fn had_mixed_line_endings(&self) -> bool {
        self.mixed_line_endings
    }

    pub fn encoding(&self) -> TextEncoding {
        self.encoding
    }

    pub fn len_chars(&self) -> usize {
        self.rope.len_chars()
    }

    pub fn len_bytes(&self) -> usize {
        self.rope.len_bytes()
    }

    pub fn len_lines(&self) -> usize {
        self.rope.len_lines()
    }

    pub fn line(&self, line: usize) -> Option<RopeSlice<'_>> {
        (line < self.rope.len_lines()).then(|| self.rope.line(line))
    }

    /// Length of `line` in chars, excluding the line break.
    pub fn line_len_chars(&self, line: usize) -> usize {
        position::line_len_chars(&self.rope, line)
    }

    /// Text of the char range, clamped to the document.
    pub fn slice_to_string(&self, range: Range<usize>) -> String {
        let end = range.end.min(self.len_chars());
        let start = range.start.min(end);
        self.rope.slice(start..end).to_string()
    }

    /// The complete text. Allocates a copy; avoid on hot paths.
    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    pub fn char_at(&self, char_offset: usize) -> Option<char> {
        (char_offset < self.len_chars()).then(|| self.rope.char(char_offset))
    }

    pub fn char_to_byte(&self, char_offset: usize) -> usize {
        self.rope
            .char_to_byte(position::clamp_char(&self.rope, char_offset))
    }

    pub fn byte_to_char(&self, byte_offset: usize) -> usize {
        self.rope.byte_to_char(byte_offset.min(self.len_bytes()))
    }

    pub fn char_to_position(&self, char_offset: usize) -> TextPosition {
        position::char_to_position(&self.rope, char_offset)
    }

    pub fn position_to_char(&self, position: TextPosition) -> usize {
        position::position_to_char(&self.rope, position)
    }

    pub fn char_to_utf16(&self, char_offset: usize) -> Utf16Position {
        position::char_to_utf16_position(&self.rope, char_offset)
    }

    pub fn utf16_to_char(&self, position: Utf16Position) -> usize {
        position::utf16_position_to_char(&self.rope, position)
    }

    /// Strict form of [`Document::utf16_to_char`] for positions from other
    /// processes: `None` instead of clamping an invalid position.
    pub fn checked_utf16_to_char(&self, position: Utf16Position) -> Option<usize> {
        position::checked_utf16_position_to_char(&self.rope, position)
    }

    /// Length in UTF-16 code units.
    pub fn len_utf16(&self) -> usize {
        self.rope.len_utf16_cu()
    }

    /// Absolute UTF-16 code-unit offset of a char offset (clamped).
    pub fn char_to_utf16_offset(&self, char_offset: usize) -> usize {
        self.rope
            .char_to_utf16_cu(char_offset.min(self.rope.len_chars()))
    }

    /// Strict conversion of an absolute UTF-16 offset from another process:
    /// `None` past the end or inside a surrogate pair. Never clamps.
    pub fn checked_utf16_offset_to_char(&self, offset: usize) -> Option<usize> {
        checked_utf16_offset_to_char(&self.rope, offset)
    }

    pub fn char_to_byte_position(&self, char_offset: usize) -> ByteTextPosition {
        position::char_to_byte_position(&self.rope, char_offset)
    }

    pub fn line_to_char(&self, line: usize) -> usize {
        self.rope
            .line_to_char(line.min(self.rope.len_lines().saturating_sub(1)))
    }

    pub fn char_to_line(&self, char_offset: usize) -> usize {
        self.rope
            .char_to_line(position::clamp_char(&self.rope, char_offset))
    }

    // ---- dirty state -------------------------------------------------------

    /// True if the text differs from the last loaded or saved state.
    pub fn is_dirty(&self) -> bool {
        self.saved_state != Some(self.history.current_state())
    }

    /// Record that the current text has been written to disk.
    pub fn mark_saved(&mut self) {
        self.saved_state = Some(self.history.current_state());
        self.mixed_line_endings = false;
        self.history.seal();
    }

    /// Start an asynchronous save of the current text. Later edits start a
    /// new undo entry, so [`Document::finish_save`] can tell exactly which
    /// text was written.
    pub fn begin_save(&mut self) -> SaveMarker {
        self.history.seal();
        SaveMarker {
            state: self.history.current_state(),
            revision: self.revision,
        }
    }

    /// Record that the text described by `marker` reached the disk. Edits
    /// made since [`Document::begin_save`] keep the document dirty.
    pub fn finish_save(&mut self, marker: SaveMarker) {
        self.saved_state = Some(marker.state);
        if marker.revision == self.revision {
            self.mixed_line_endings = false;
        }
        self.history.seal();
    }

    // ---- editing -----------------------------------------------------------

    /// Apply edits as one undoable transaction. Each edit's range refers to the
    /// document state after the preceding edits in the same call.
    pub fn apply(
        &mut self,
        edits: Vec<Edit>,
        selection_before: Selection,
        selection_after: Selection,
        hint: EditGroupHint,
    ) -> Result<Vec<AppliedChange>, DocumentError> {
        self.apply_set(edits, selection_before.into(), selection_after.into(), hint)
    }

    /// [`Document::apply`] for several selections (multi-cursor): the edits
    /// are one undo step, and undo and redo restore every selection range.
    /// Typing or deleting at the same cursors keeps merging into one step,
    /// as with one cursor, when the edits come in descending offset order
    /// (each in the coordinates before the call), as replicas send them.
    pub fn apply_set(
        &mut self,
        edits: Vec<Edit>,
        selection_before: SelectionSet,
        selection_after: SelectionSet,
        hint: EditGroupHint,
    ) -> Result<Vec<AppliedChange>, DocumentError> {
        // Validate against a simulated length first so a bad edit never leaves
        // the document half-modified.
        let mut len = self.len_chars();
        for edit in &edits {
            if edit.range.start > edit.range.end || edit.range.end > len {
                return Err(DocumentError::InvalidRange {
                    start: edit.range.start,
                    end: edit.range.end,
                    len,
                });
            }
            len = len - (edit.range.end - edit.range.start) + edit.text.chars().count();
        }

        let mut records = Vec::with_capacity(edits.len());
        let mut applied = Vec::with_capacity(edits.len());
        for edit in edits {
            if edit.range.is_empty() && edit.text.is_empty() {
                continue;
            }
            let removed = self.rope.slice(edit.range.clone()).to_string();
            let change = self.apply_primitive(edit.range.start, edit.range.end, &edit.text);
            records.push(ChangeRecord {
                start: edit.range.start,
                removed,
                inserted: edit.text,
            });
            applied.push(change);
        }
        if !records.is_empty() {
            self.history.record(
                records,
                selection_before,
                selection_after.clamped(self.len_chars()),
                hint,
                self.saved_state,
            );
        }
        Ok(applied)
    }

    /// Mark an undo boundary: the next edit will not merge with the previous.
    pub fn break_undo_group(&mut self) {
        self.history.seal();
    }

    /// Bytes kept for undo and redo (at most [`crate::MAX_UNDO_BYTES`],
    /// or the newest edit alone).
    pub fn undo_bytes(&self) -> usize {
        self.history.bytes()
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    /// Undo the last transaction. Returns the changes applied and the
    /// selection to restore, or `None` if there is nothing to undo.
    pub fn undo(&mut self) -> Option<(Vec<AppliedChange>, Selection)> {
        self.undo_set().map(|(changes, set)| (changes, set.primary))
    }

    /// Redo the last undone transaction.
    pub fn redo(&mut self) -> Option<(Vec<AppliedChange>, Selection)> {
        self.redo_set().map(|(changes, set)| (changes, set.primary))
    }

    /// [`Document::undo`], restoring every selection range.
    pub fn undo_set(&mut self) -> Option<(Vec<AppliedChange>, SelectionSet)> {
        let entry = self.history.pop_undo()?;
        let mut applied = Vec::with_capacity(entry.changes.len());
        for record in entry.changes.iter().rev() {
            let end = record.inserted_end();
            applied.push(self.apply_primitive(record.start, end, &record.removed));
        }
        let selection = entry.selection_before.clone().clamped(self.len_chars());
        self.history.push_redo(entry);
        Some((applied, selection))
    }

    /// [`Document::redo`], restoring every selection range.
    pub fn redo_set(&mut self) -> Option<(Vec<AppliedChange>, SelectionSet)> {
        let entry = self.history.pop_redo()?;
        let mut applied = Vec::with_capacity(entry.changes.len());
        for record in &entry.changes {
            let end = record.start + record.removed.chars().count();
            applied.push(self.apply_primitive(record.start, end, &record.inserted));
        }
        let selection = entry.selection_after.clone().clamped(self.len_chars());
        self.history.push_undo_from_redo(entry);
        Some((applied, selection))
    }

    /// Replace `start..end` (chars) with `text` without touching history.
    fn apply_primitive(&mut self, start: usize, end: usize, text: &str) -> AppliedChange {
        let start_byte = self.rope.char_to_byte(start);
        let old_end_byte = self.rope.char_to_byte(end);
        let start_position = position::char_to_byte_position(&self.rope, start);
        let old_end_position = position::char_to_byte_position(&self.rope, end);
        let start_utf16 = position::char_to_utf16_position(&self.rope, start);
        let old_end_utf16 = position::char_to_utf16_position(&self.rope, end);
        let start_utf16_offset = self.rope.char_to_utf16_cu(start);
        let old_end_utf16_offset = self.rope.char_to_utf16_cu(end);

        if start < end {
            self.rope.remove(start..end);
        }
        if !text.is_empty() {
            self.rope.insert(start, text);
        }
        let new_end_char = start + text.chars().count();
        self.changed_from(start_byte);

        AppliedChange {
            start_char: start,
            old_end_char: end,
            new_end_char,
            start_byte,
            old_end_byte,
            new_end_byte: start_byte + text.len(),
            start_position,
            old_end_position,
            new_end_position: position::char_to_byte_position(&self.rope, new_end_char),
            start_utf16,
            old_end_utf16,
            start_utf16_offset,
            old_end_utf16_offset,
            inserted_text: text.to_owned(),
        }
    }
}

/// [`Document::checked_utf16_offset_to_char`] for any rope (for example a
/// scratch copy used to validate a batch before applying it).
pub fn checked_utf16_offset_to_char(rope: &Rope, offset: usize) -> Option<usize> {
    if offset > rope.len_utf16_cu() {
        return None;
    }
    let char_idx = rope.utf16_cu_to_char(offset);
    // Inside a surrogate pair `utf16_cu_to_char` rounds down; detect it.
    (rope.char_to_utf16_cu(char_idx) == offset).then_some(char_idx)
}

struct Decoded {
    text: String,
    line_ending: LineEnding,
    mixed: bool,
    encoding: TextEncoding,
}

fn decode(bytes: &[u8]) -> Result<Decoded, DocumentError> {
    if bytes.len() > MAX_DOCUMENT_BYTES {
        return Err(DocumentError::TooLarge {
            size: bytes.len(),
            limit: MAX_DOCUMENT_BYTES,
        });
    }
    let (bom, body) = match bytes.strip_prefix(UTF8_BOM) {
        Some(rest) => (true, rest),
        None => (false, bytes),
    };
    if body[..body.len().min(BINARY_SNIFF_BYTES)].contains(&0) {
        return Err(DocumentError::Binary);
    }
    let text = std::str::from_utf8(body).map_err(|err| DocumentError::NotUtf8 {
        valid_up_to: err.valid_up_to() + if bom { UTF8_BOM.len() } else { 0 },
    })?;

    let crlf = text.matches("\r\n").count();
    let lf = text.matches('\n').count() - crlf;
    let line_ending = if crlf > lf {
        LineEnding::Crlf
    } else {
        LineEnding::Lf
    };
    let text = if crlf > 0 {
        text.replace("\r\n", "\n")
    } else {
        text.to_owned()
    };
    Ok(Decoded {
        text,
        line_ending,
        mixed: crlf > 0 && lf > 0,
        encoding: TextEncoding { bom },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caret(offset: usize) -> Selection {
        Selection::caret(offset)
    }

    fn insert(doc: &mut Document, at: usize, text: &str, hint: EditGroupHint) {
        let end = at + text.chars().count();
        doc.apply(vec![Edit::insert(at, text)], caret(at), caret(end), hint)
            .unwrap();
    }

    #[test]
    fn a_document_tells_where_its_text_first_changed() {
        let mut doc = Document::from_text("alpha beta\ngamma");
        let opened = doc.revision();
        assert_eq!(doc.first_change_since(opened), Some(16));
        doc.apply_primitive(11, 12, "G");
        let second = doc.revision();
        doc.apply_primitive(16, 16, "!");
        assert_eq!(doc.first_change_since(opened), Some(11));
        assert_eq!(doc.first_change_since(second), Some(16));
        // A revision still to come belongs to other text.
        assert_eq!(doc.first_change_since(Revision(99)), None);
        doc.reload_from(Document::from_text("new"));
        assert_eq!(doc.first_change_since(second), Some(0));
        for _ in 0..KEPT_STARTS {
            doc.apply_primitive(3, 3, "x");
        }
        assert_eq!(doc.first_change_since(second), None, "too long ago");
        assert_ne!(doc.id(), Document::new().id());
    }

    #[test]
    fn absolute_utf16_offsets_count_surrogate_pairs() {
        // "a😀b\né": 😀 is two UTF-16 units and one char.
        let mut doc = Document::from_text("a\u{1F600}b\n\u{e9}");
        assert_eq!(doc.len_utf16(), 6);
        assert_eq!(doc.char_to_utf16_offset(2), 3);
        assert_eq!(doc.checked_utf16_offset_to_char(3), Some(2));
        assert_eq!(doc.checked_utf16_offset_to_char(2), None, "inside the pair");
        assert_eq!(doc.checked_utf16_offset_to_char(6), Some(5));
        assert_eq!(doc.checked_utf16_offset_to_char(7), None, "past the end");
        let changes = doc
            .apply(
                vec![Edit::replace(2..3, "\u{1F680}!")],
                caret(2),
                caret(4),
                EditGroupHint::Standalone,
            )
            .unwrap();
        assert_eq!(changes[0].start_utf16_offset, 3);
        assert_eq!(changes[0].old_end_utf16_offset, 4);
        let (undone, _) = doc.undo().unwrap();
        // Undo reports offsets in the text it changes (after the redo state).
        assert_eq!(undone[0].start_utf16_offset, 3);
        assert_eq!(undone[0].old_end_utf16_offset, 6);
        let reload = doc.reload_from(Document::from_text("x"));
        assert_eq!(
            (reload.start_utf16_offset, reload.old_end_utf16_offset),
            (0, 6)
        );
    }

    #[test]
    fn loads_empty_file() {
        let doc = Document::from_bytes(b"").unwrap();
        assert_eq!(doc.len_chars(), 0);
        assert_eq!(doc.len_lines(), 1);
        assert!(!doc.is_dirty());
        assert_eq!(doc.to_bytes(), b"");
    }

    #[test]
    fn rejects_binary_and_invalid_utf8() {
        assert_eq!(
            Document::from_bytes(b"abc\0def").unwrap_err(),
            DocumentError::Binary
        );
        assert_eq!(
            Document::from_bytes(b"ok\xff").unwrap_err(),
            DocumentError::NotUtf8 { valid_up_to: 2 }
        );
    }

    #[test]
    fn preserves_crlf_and_bom() {
        let bytes = b"\xEF\xBB\xBFone\r\ntwo\r\n";
        let doc = Document::from_bytes(bytes).unwrap();
        assert_eq!(doc.text(), "one\ntwo\n");
        assert_eq!(doc.line_ending(), LineEnding::Crlf);
        assert!(doc.encoding().bom);
        assert_eq!(doc.to_bytes(), bytes);
    }

    #[test]
    fn mixed_line_endings_are_flagged_and_normalised() {
        let doc = Document::from_bytes(b"a\r\nb\r\nc\n").unwrap();
        assert!(doc.had_mixed_line_endings());
        assert_eq!(doc.line_ending(), LineEnding::Crlf);
        assert_eq!(doc.to_bytes(), b"a\r\nb\r\nc\r\n");
    }

    #[test]
    fn multibyte_edits_report_all_coordinates() {
        let mut doc = Document::from_text("aé😀z");
        let changes = doc
            .apply(
                vec![Edit::replace(2..3, "中")],
                caret(2),
                caret(3),
                EditGroupHint::Standalone,
            )
            .unwrap();
        assert_eq!(doc.text(), "aé中z");
        let c = &changes[0];
        assert_eq!((c.start_char, c.old_end_char, c.new_end_char), (2, 3, 3));
        assert_eq!((c.start_byte, c.old_end_byte, c.new_end_byte), (3, 7, 6));
        assert_eq!(c.start_utf16.character, 2);
        assert_eq!(c.old_end_utf16.character, 4);
    }

    #[test]
    fn invalid_range_leaves_document_untouched() {
        let mut doc = Document::from_text("abc");
        let err = doc
            .apply(
                vec![Edit::insert(1, "x"), Edit::delete(2..10)],
                caret(0),
                caret(0),
                EditGroupHint::Standalone,
            )
            .unwrap_err();
        assert!(matches!(err, DocumentError::InvalidRange { .. }));
        assert_eq!(doc.text(), "abc");
        assert_eq!(doc.revision(), Revision(0));
        assert!(!doc.is_dirty());
    }

    #[test]
    fn typing_is_undone_as_a_word_and_dirty_state_tracks_saves() {
        let mut doc = Document::from_text("");
        for (i, ch) in "hello".chars().enumerate() {
            insert(&mut doc, i, &ch.to_string(), EditGroupHint::Typing);
        }
        insert(&mut doc, 5, " ", EditGroupHint::Typing);
        insert(&mut doc, 6, "w", EditGroupHint::Typing);
        assert!(doc.is_dirty());

        // "hello " merges; "w" starts a new group after whitespace.
        doc.undo().unwrap();
        assert_eq!(doc.text(), "hello ");
        doc.undo().unwrap();
        assert_eq!(doc.text(), "");
        assert!(!doc.is_dirty(), "undo back to the loaded text is clean");
        assert!(doc.undo().is_none());

        doc.redo().unwrap();
        doc.mark_saved();
        assert!(!doc.is_dirty());
        insert(&mut doc, 6, "x", EditGroupHint::Typing);
        assert!(doc.is_dirty());
        doc.undo().unwrap();
        assert_eq!(doc.text(), "hello ");
        assert!(!doc.is_dirty(), "undo back to the saved text is clean");
    }

    /// The oldest edits are forgotten beyond a number and beyond a size.
    /// What is left after undoing all there is is not the loaded text, so
    /// it must not count as saved.
    #[test]
    fn undo_is_bounded_and_forgotten_edits_are_not_clean() {
        let mut doc = Document::from_text("");
        for i in 0..crate::history::MAX_UNDO_ENTRIES + 1 {
            insert(&mut doc, i, "x", EditGroupHint::Standalone);
        }
        while doc.undo().is_some() {}
        assert_eq!(doc.text(), "x", "the first insertion cannot be undone");
        assert!(doc.is_dirty(), "the file on disk is empty");
        assert!(doc.redo().is_some());

        let block = 1024 * 1024;
        let mut doc = Document::from_text(&"a".repeat(block));
        let replace = |doc: &mut Document, with: char| {
            let text = with.to_string().repeat(block);
            let edit = Edit {
                range: 0..block,
                text,
            };
            doc.apply(vec![edit], caret(0), caret(0), EditGroupHint::Standalone)
                .unwrap();
        };
        for i in 0..40u8 {
            replace(&mut doc, char::from(b'b' + i % 20));
            if i == 4 {
                doc.mark_saved();
            }
        }
        // Two blocks for each step: what it took out and what it put in.
        assert!(doc.undo_bytes() <= crate::MAX_UNDO_BYTES);
        assert!(doc.undo_bytes() > crate::MAX_UNDO_BYTES - 3 * block);
        let mut steps = 0;
        while doc.undo().is_some() {
            steps += 1;
        }
        assert_eq!(steps, 31);
        assert!(doc.is_dirty(), "the saved text was forgotten");
        while doc.redo().is_some() {}
        assert!(doc.undo_bytes() <= crate::MAX_UNDO_BYTES);
        // A new edit after an undo lets go of what could be redone.
        while doc.undo().is_some() {}
        insert(&mut doc, 0, "y", EditGroupHint::Standalone);
        assert!(doc.undo_bytes() < 1024, "{}", doc.undo_bytes());

        // One edit larger than the bound can still be undone.
        let mut doc = Document::from_text("");
        let huge = "z".repeat(crate::MAX_UNDO_BYTES + 1);
        insert(&mut doc, 0, &huge, EditGroupHint::Standalone);
        assert!(doc.undo().is_some());
        assert_eq!(doc.text(), "");
        assert!(!doc.is_dirty());
    }

    #[test]
    fn typing_after_save_does_not_merge_into_saved_state() {
        let mut doc = Document::from_text("");
        insert(&mut doc, 0, "a", EditGroupHint::Typing);
        doc.mark_saved();
        insert(&mut doc, 1, "b", EditGroupHint::Typing);
        assert!(doc.is_dirty());
        doc.undo().unwrap();
        assert_eq!(doc.text(), "a");
        assert!(!doc.is_dirty());
    }

    #[test]
    fn backspace_sequence_merges_and_restores() {
        let mut doc = Document::from_text("abcdef");
        for end in (3..=6).rev() {
            doc.apply(
                vec![Edit::delete(end - 1..end)],
                caret(end),
                caret(end - 1),
                EditGroupHint::Deleting,
            )
            .unwrap();
        }
        assert_eq!(doc.text(), "ab");
        let (_, selection) = doc.undo().unwrap();
        assert_eq!(doc.text(), "abcdef");
        assert_eq!(selection, caret(6));
    }

    #[test]
    fn mixed_transaction_undo_redo_sequence() {
        let mut doc = Document::from_text("one two three");
        doc.apply(
            vec![Edit::replace(4..7, "2"), Edit::insert(0, ">> ")],
            caret(0),
            caret(0),
            EditGroupHint::Standalone,
        )
        .unwrap();
        assert_eq!(doc.text(), ">> one 2 three");
        insert(&mut doc, 14, "!", EditGroupHint::Standalone);
        assert_eq!(doc.text(), ">> one 2 three!");

        doc.undo().unwrap();
        doc.undo().unwrap();
        assert_eq!(doc.text(), "one two three");
        doc.redo().unwrap();
        assert_eq!(doc.text(), ">> one 2 three");
        // A new edit clears the redo stack.
        insert(&mut doc, 0, "#", EditGroupHint::Standalone);
        assert!(!doc.can_redo());
        assert_eq!(doc.text(), "#>> one 2 three");
    }

    #[test]
    fn revisions_increase_on_every_change() {
        let mut doc = Document::from_text("x");
        let r0 = doc.revision();
        insert(&mut doc, 1, "y", EditGroupHint::Standalone);
        let r1 = doc.revision();
        doc.undo().unwrap();
        let r2 = doc.revision();
        doc.redo().unwrap();
        let r3 = doc.revision();
        assert!(r0 < r1 && r1 < r2 && r2 < r3);
    }

    #[test]
    fn reload_resets_history_and_dirty_state() {
        let mut doc = Document::from_text("old");
        insert(&mut doc, 3, "!", EditGroupHint::Standalone);
        doc.reload_from_bytes(b"new\r\ncontent").unwrap();
        assert_eq!(doc.text(), "new\ncontent");
        assert!(!doc.is_dirty());
        assert!(!doc.can_undo());
        assert_eq!(doc.line_ending(), LineEnding::Crlf);
    }

    #[test]
    fn rejects_oversized_input() {
        let big = vec![b'a'; MAX_DOCUMENT_BYTES + 1];
        assert!(matches!(
            Document::from_bytes(&big),
            Err(DocumentError::TooLarge { .. })
        ));
    }

    #[test]
    fn edits_during_an_async_save_keep_the_document_dirty() {
        let mut doc = Document::from_text("ab");
        let mut sel = Selection::caret(2);
        doc.execute(&mut sel, crate::EditCommand::Type("c".into()))
            .unwrap();
        let marker = doc.begin_save();
        // Typing continues while the write is in flight; it would normally
        // merge into the same undo entry.
        doc.execute(&mut sel, crate::EditCommand::Type("d".into()))
            .unwrap();
        doc.finish_save(marker);
        assert!(doc.is_dirty(), "the typed `d` was not written");
        doc.undo();
        assert!(!doc.is_dirty(), "undo returns to exactly the saved text");
        assert_eq!(doc.text(), "abc");

        let marker = doc.begin_save();
        doc.finish_save(marker);
        assert!(!doc.is_dirty());
    }

    #[test]
    fn reload_from_a_decoded_document_matches_reload_from_bytes() {
        let bytes = b"\xEF\xBB\xBFa\r\nb\r\n";
        let mut a = Document::from_text("old 😀 text");
        let mut b = Document::from_text("old 😀 text");
        let mut sel = Selection::caret(0);
        a.execute(&mut sel, crate::EditCommand::Type("x".into()))
            .unwrap();
        b.execute(&mut sel, crate::EditCommand::Type("x".into()))
            .unwrap();
        let before = a.revision();
        let change_a = a.reload_from_bytes(bytes).unwrap();
        let change_b = b.reload_from(Document::from_bytes(bytes).unwrap());
        assert_eq!(change_a, change_b);
        assert_eq!(a.text(), b.text());
        assert_eq!(a.to_bytes(), b.to_bytes());
        assert_eq!(b.to_bytes(), bytes);
        assert!(b.revision() > before && !b.is_dirty() && !b.can_undo());
        assert_eq!(b.snapshot().to_bytes(), bytes);
    }
}
