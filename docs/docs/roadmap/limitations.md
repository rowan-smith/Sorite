---
title: Known limitations
---

# Known limitations

## Platform

- Only Linux (X11 under Xvfb, Mesa software rendering) has been run. macOS and Windows compile in CI but have not been launched. Wayland is enabled but untested.
- No installers or releases; build from source.

## Editing

- One caret and one selection; no multi-cursor, line operations or bracket-match highlighting. Find highlights only the current match (as the selection), not every match.
- Auto-indent is one level after `(`, `[` or `{`; there is no language-aware indentation or reformatting.
- Columns count Unicode scalar values; caret movement and deletion use grapheme clusters. Right-to-left text, ligatures and complex script shaping are not handled by the egui text layout.
- IME commit events are inserted; the composition preview is not drawn inline.
- Tab characters are not expanded to a configurable width; **Tab** inserts four spaces.
- Only UTF-8. Mixed line endings are normalised on save.
- Files over 64 MiB do not open; files over 1 MiB open without syntax highlighting.
- The editor area has an accessible name (`Editor: <file>`) but does not expose its text, so screen readers cannot read it.

## Workspace and files

- No file watcher: external changes are detected when the window regains focus or on save. Saves compare content, so same-size edits are caught at save time.
- Saving replaces the file: hard links are split and ACLs or extended attributes are not copied. See [safe saving](../architecture/lifecycle.md#safe-saving).
- **Save As** never replaces an existing file.
- Renaming is no-clobber only on Linux; elsewhere it checks then renames. No move by drag and drop, no copy, and no trash: **Delete** removes for good after confirmation.
- Find in Files searches files on disk, not unsaved text in open editors. Literal and regular-expression search only; no search index.
- A multi-file change is atomic in memory; saving it is per file and can partly fail (the failures are listed).
- One folder per window; no multi-root workspaces.
- The native file picker on Linux needs an XDG desktop portal; without one, type the path.

## Languages

- Semantic features: diagnostics and go-to-definition only. Completion, hover, references, rename, formatting and code actions are not wired to the UI (rename and code actions will use the transaction engine, whose `WorkspaceEdit` conversion exists and is tested).
- Only rust-analyzer is configured; TypeScript has syntax highlighting but no server.
- Go-to-definition opens the first location when there are several.
- The initial parse of a large file (up to 1 MiB) runs on the UI thread (~0.1 s at 900 KB).

## Extensions, profiles, AI

- Extensions are declarative only; no code-executing runtime, signing or marketplace.
- Changing profile requires a restart; profiles do not configure keybindings or layout.
- AI: only Explain Selection; tested against a local OpenAI-compatible server, not against hosted services. Keys come from environment variables only (keychain comes with task 017). Automatic completion has a grant type but no feature or saved opt-in yet.

## Engineering

- Headless UI tests (`egui_kittest`) cover the editing, search, review and recovery workflows; rendering is not compared with screenshots.
- Performance numbers come from one cloud VM without a GPU.
- Freed memory is not returned to the OS by glibc after closing large documents.
- The CLA is a draft; no signing workflow exists.
