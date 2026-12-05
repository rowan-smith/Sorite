---
title: Known limitations
---

# Known limitations

## Platform

- Only Linux (X11 under Xvfb, Mesa software rendering) has been run. macOS and Windows compile in CI but have not been launched. Wayland is enabled but untested.
- No installers or releases; build from source.

## Editing

- One caret and one selection; no multi-cursor, find/replace, go-to-line, line operations, auto-indent beyond copying the previous line's indentation, or bracket matching.
- Caret movement counts Unicode scalar values, not grapheme clusters. Right-to-left text, ligatures and complex script shaping are not handled by the egui text layout.
- IME commit events are inserted; the composition preview is not drawn inline.
- Tab characters are not expanded to a configurable width; **Tab** inserts four spaces.
- Only UTF-8. Mixed line endings are normalised on save.
- Files over 64 MiB do not open; files over 1 MiB open without syntax highlighting.
- The editor area has no AccessKit description yet, so screen readers cannot read the text.

## Workspace and files

- No file watcher: external changes are detected when the window regains focus or on save. Saves compare content, so same-size edits are caught at save time.
- Saving replaces the file: hard links are split and ACLs or extended attributes are not copied. See [safe saving](../architecture/lifecycle.md#safe-saving).
- **Save As** takes a typed path and never replaces an existing file.
- No file creation, rename or delete from the explorer; **Refresh Explorer** re-reads the tree.
- One folder per window; no multi-root workspaces.
- The **Open Folder** dialog takes a typed path; no native file picker.

## Languages

- Semantic features: diagnostics and go-to-definition only. Completion, hover, references, rename, formatting and code actions are not wired to the UI.
- Only rust-analyzer is configured; TypeScript has syntax highlighting but no server.
- Go-to-definition opens the first location when there are several.
- The initial parse of a large file (up to 1 MiB) runs on the UI thread (~0.1 s at 900 KB).

## Extensions, profiles, AI

- Extensions are declarative only; no code-executing runtime, signing or marketplace.
- Changing profile requires a restart; profiles do not configure keybindings or layout.
- AI: only Explain Selection; tested against a local OpenAI-compatible server, not against hosted services. Keys come from environment variables only (keychain comes with task 017). Automatic completion has a grant type but no feature or saved opt-in yet.

## Engineering

- No automated UI tests.
- Performance numbers come from one cloud VM without a GPU.
- Freed memory is not returned to the OS by glibc after closing large documents.
- The CLA is a draft; no signing workflow exists.
