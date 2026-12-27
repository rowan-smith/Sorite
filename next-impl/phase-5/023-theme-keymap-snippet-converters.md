# P5-023 — Converters for themes, keymaps and snippets of other editors

**Task identifier:** P5-023. **Priority:** P2. After P5-014 and P5-022. Approved by the owner on 2026-12-27 (/docs/docs/roadmap/phase-4-validation.md#p4-036a-owner). Assessment: /docs/docs/roadmap/extension-ecosystem-interoperability.md.

## Requirements

- Colour themes and keymaps of VS Code and IntelliJ, beside the icon importer that exists; snippets and live templates that P5-022 can express.
- Only files the person picked, offline. Nothing is run and nothing fetched.
- The result is an ordinary Sorite package that passes the ordinary checks. Its origin and licence are kept and shown; without a licence the person is told so.
- A list of what could not be converted and what lost something, before the person installs it.
- Input is hostile: sizes, nesting, links and paths are bounded, as for icon packs.
- A page that explains how language servers and debug adapters which exist on their own are used with Sorite's existing contracts.

## Not part of it

Running extensions of other editors, Open VSX, TextMate grammars (P4H-012), IntelliJ plugins.
