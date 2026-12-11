---
title: Text representation
---

# Text representation

Each document is a [`ropey`](https://docs.rs/ropey) rope plus an undo history. A rope makes insertions, deletions and line lookups O(log n) without copying the document, which keeps typing cost independent of file size (the measured core edit is microseconds even in a 2 MB file; see [performance](../performance.md)).

## Coordinates

Four coordinate systems meet in an editor. They are separate types or explicitly named functions and are never converted implicitly.

| Name | Unit | Used by |
|---|---|---|
| char offset | Unicode scalar values from document start | Canonical: selections, edits, decorations |
| byte offset | UTF-8 bytes | Tree-sitter, regex decorations |
| `TextPosition` | line + column in scalar values | UI and status bar (shown 1-based) |
| `Utf16Position` | line + column in UTF-16 code units | Language Server Protocol |

Conversions clamp out-of-range input instead of panicking, so positions from a stale UI state or a misbehaving server cannot crash the editor.

:::note[Grapheme clusters]

Columns and stored offsets count scalar values. Caret movement, **Backspace** and **Delete** work on extended grapheme clusters (Unicode segmentation via the `unicode-segmentation` crate), so a flag, a ZWJ emoji sequence or a letter with combining marks moves and deletes as one unit. Vertical movement and conversions from other coordinates that land inside a cluster snap to its start. `Document::{prev,next}_grapheme_boundary` read the rope chunk by chunk, so clusters that span chunks are handled without copying the text.

:::

## Line endings and encoding

- Files are decoded as UTF-8. A UTF-8 byte-order mark is remembered and written back.
- CRLF files are normalised to `\n` in memory and converted back on save. Files with mixed endings are flagged when opened; saving normalises them to the dominant style.
- Binary and non-UTF-8 files are refused with a message. Other encodings are not supported yet.
- `ide-text` decodes bytes it is given; it never touches the filesystem. Reading and writing files, with their size limit and safety checks, belongs to `ide-core` (see [document lifecycle](./lifecycle.md#documents)). A reload replaces the whole text as one change, clears undo history and leaves the document clean; a reload that fails decoding changes nothing.

## Edits, undo and dirty state

- An edit is a list of `(char range, replacement)` applied as one transaction. All ranges are validated before anything changes.
- Every change returns an `AppliedChange` describing it in char, byte, line/byte-column and UTF-16 terms (line and column for LSP, absolute code-unit offsets for a WebView editor), which is exactly what Tree-sitter, LSP and editor replicas need.
- Consecutive single-character typing is merged into one undo step until whitespace, a caret move or a save; consecutive backspaces merge likewise. History is capped at 10 000 steps.
- **Several cursors.** `apply_set` takes a `SelectionSet` (a primary selection plus up to 999 others) before and after the edit. One call is one undo step, and `undo_set`/`redo_set` restore every range. Typing or deleting at the same cursors merges keystroke by keystroke, as with one cursor, when each step's edits come in descending offset order in the coordinates before the step (the order replicas apply them). Any other shape is still applied correctly, as separate undo steps. `ide-core` keeps the extra ranges as `secondary_selections`. A replica edit that does not set them clears them; the core's own editing commands keep and map them (below).
- Every state has an id. The document is dirty when the current id differs from the id at the last save, so undoing back to the saved text makes it clean again.
- A revision counter increases with every change (including undo/redo) and never goes back, even on reload. Language-server versions are derived from it, and stale results are discarded.
- `snapshot()` captures the rope, line ending and BOM for another thread to serialise. `begin_save`/`finish_save` mark exactly the text that was written, so edits made during a background save keep the document dirty.
- `execute_with(selection, command, EditOptions)` adds typing conveniences, each a single undo step:
  - **Auto-close:** typing `(`, `[`, `{` or `"` inserts the pair when the next character is whitespace, a closer or the end of the file. A quote is not paired after a letter or digit. With a selection, the opener wraps it. Typing a closer that is already next steps over it, and **Backspace** between an empty pair deletes both.
  - **Auto-indent:** **Enter** copies the line's indentation and adds one level after an opener. Between a pair it puts the closer on its own line. The indent unit (tab or four spaces) follows the line.

  Both are on by default and can be turned off in `[editor]` settings; `execute` keeps the plain behaviour for callers such as tests and tools.
- `execute_each_with(selections, command, EditOptions)` runs a command at every selection of a `SelectionSet`, with the same rules, as one transaction and one undo step that restores every range. `Ide::edit` uses it, so every frontend that calls the core gets the same multi-caret typing:
  - The set is normalised first (`SelectionSet::normalized`): ranges are sorted, overlapping ranges merge, and a caret touching a range or another caret joins it. Two selections that only touch stay apart. The primary stays the primary.
  - Each selection's edit is worked out against the text before the command, so each caret gets its own conveniences: a caret before `)` steps over it while another caret inserts. Where two edits would overlap (Backspace in an empty pair next to another caret), the first in document order wins and the other selection moves with the text.
  - Afterwards the set is normalised again, so carets that meet become one. Typing and deleting at the same carets merge into one undo step exactly as with one caret. A set with no secondaries takes the single-selection path unchanged.
  - `Ide::move_caret` moves every caret (only the primary remembers its column), `Ide::set_selections` sets them all, and `set_selection` and `select_all` leave one selection.

  The WebView's multi-caret behaviour is recorded in `apps/desktop-web/tests/typing-vectors-multicaret.json`, and `typing_vectors.rs` checks the core against it. Two differences are deliberate and listed in [known limitations](../roadmap/limitations.md#editing).
- `checked_utf16_to_char` converts positions from other processes strictly: a missing line, a column past the line end or inside a surrogate pair gives `None`. The clamping conversion remains for UI input.
- `checked_utf16_offset_to_char` does the same for absolute UTF-16 offsets (used by [editor replicas](./desktop-web.md#document-sync)).
