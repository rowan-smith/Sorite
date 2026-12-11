---
title: Editing in the native editor
---

# Editing in the native editor

This page covers the editing features of the native editor: the editor of the native workbench and of the egui app. The WebView workbench stays the default until the native one is ready, and its editor has the same features. Keys are the Windows and Linux defaults; macOS uses ⌘ for Ctrl and ⌥ for Alt. Every command is also in the command palette (**Ctrl+Shift+P**), and you can rebind it in the key map ([keyboard](./keyboard.md)).

## Several carets and selections

| To | Do |
|---|---|
| Add a caret above or below | **Ctrl+Alt+Up** / **Ctrl+Alt+Down** |
| Add a caret where you click | **Alt+click** |
| Select a column (rectangle) | **Alt+drag**. Each line gets its own selection, clipped to the line; the line under the pointer is the main one |
| Go back to one caret | **Escape** |

Typing, Enter, Backspace, Delete, Tab and paste act at every caret. Each action is one undo step. A caret at the end of a wrapped row, or at a boundary between left-to-right and right-to-left text, keeps its side through undo, redo and edits made elsewhere.

:::note
The core applies its typing rules (auto-indent, closing brackets and quotes, deleting a bracket pair) at one caret. With several carets, the editor inserts plainly for now. The core change that applies the rules at every caret is coordinated with the core's owner. Until it lands, see the [limitations](../roadmap/limitations.md#native-workbench-in-progress).
:::

## Lines

| Command | Key |
|---|---|
| Move Line Up / Down | **Alt+Up** / **Alt+Down** |
| Copy Line Up | **Shift+Alt+Up** |
| Duplicate Line (copy down) | **Shift+Alt+Down** |
| Delete Line | **Ctrl+Shift+K** |

They act on every line that has a caret or a selection, as one undo step. Neighbouring lines move together as one block.

## Folding

The fold markers in the gutter show which blocks can fold: **v** for an open block, **>** for a folded one. Click a marker, or use the keys:

| Command | Key |
|---|---|
| Fold, Unfold | **Ctrl+Shift+[** / **Ctrl+Shift+]** |
| Fold All, Unfold All | **Ctrl+Alt+[** / **Ctrl+Alt+]** |

Blocks come from the language server's folding ranges when it provides them, and from indentation otherwise. A fold stays on its block while you edit above or inside it. Folding hides lines only; the text is unchanged.

## Guides, brackets and sticky scroll

- **Indentation guides:** a thin line at each indentation level. On by default; set `indent_guides = false` under `[editor]` in `settings.toml` to turn them off.
- **Rainbow brackets:** brackets coloured by nesting depth. Off by default; set `rainbow_brackets = true` under `[editor]`. Brackets in strings and comments are not coloured.
- **Bracket matching:** the bracket at the caret and its partner are highlighted. A bracket with no partner, or the wrong one, is highlighted in the error colour.
- **Sticky scroll:** the lines that open the blocks around the top of the view stay pinned there. Click one to go to it. **View › Toggle Sticky Scroll** turns it off.

## Snippets and templates

When a completion inserts a snippet, or a template expands, its tab stops are highlighted:

- **Tab** moves to the next stop and **Shift+Tab** to the previous one.
- A stop that appears in several places is edited everywhere at once.
- **Escape**, moving the caret out of the stop, or reaching the last stop ends the snippet.

**Live templates.** Type a template's prefix and press **Tab** to expand it. Add your own in `settings.toml`:

```toml
[[template]]
prefix = "todo"
body = "// TODO(${1:who}): $0"
description = "A to-do comment"
languages = ["rust", "typescript"]   # leave out for every language
```

**Surround With Template…** (Edit menu) wraps the selection with a template that uses `$TM_SELECTED_TEXT`. Brackets and quotes are built in.

## Find and replace

**Ctrl+F** opens the find bar, and **Ctrl+H** opens it with the replace field.

- **Enter** and **Shift+Enter** go to the next and previous match.
- The bar offers match case, whole word and regular expression.
- Every match in the file is highlighted, and the bar shows which one is selected, such as *2 of 12*.
- **Escape** closes the bar and returns to the editor.

## Formatting

**Format Document** and **Format Selection** ask the language server to format. With `format_on_save = true` under `[editor]` (or under a language's own section, such as `[language.rust]`), **Ctrl+S** formats first and then saves. The file is saved even if the server does not answer.

## Gutter

From left to right, the gutter shows:

1. Breakpoints.
2. The debugger's position and predictions.
3. Fold markers.
4. Line numbers.
5. Change marks: a bar beside lines added (green) or changed (the theme's information colour), and a small wedge where lines were deleted, all against the version control base (for Git, the index). The marks follow your edits until the next comparison.

Clicking the breakpoint column sets or clears a breakpoint. Clicking a change mark does nothing yet: the preview of the old lines with Revert, and moving between changes, come with the version control views.
