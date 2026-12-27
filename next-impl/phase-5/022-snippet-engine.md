# P5-022 — One snippet engine

**Task identifier:** P5-022. **Priority:** P2. After P5-012, before P5-023. Approved by the owner on 2026-12-27 (/docs/docs/roadmap/phase-4-validation.md#p4-036a-owner).

## Objective

One engine for snippets with placeholders, used by Sorite's own snippets, completions of language servers and imported ones.

## Requirements

- Tab stops in order and a last one, placeholders with a default, linked placeholders that change together, moving on and back.
- Cancelling leaves the text as it is; one undo takes the whole insertion back. The core owns text, selection and undo.
- The syntax language servers send (LSP snippets), with a test for each construct. An unknown construct is inserted as text and never run.
- VS Code snippets and IntelliJ live templates only where the meaning is the same. Variables come from a fixed list; none reads the clipboard, a file or the environment without the person knowing.
- Bounds on size, nesting and the number of placeholders. No command or script in a snippet is ever run.
- Works with several cursors, input methods, folding and a language server's own edits beside the insertion.

## Inspect first

What completion does with `insertTextFormat` today, templates and postfix completion (P4-023).
