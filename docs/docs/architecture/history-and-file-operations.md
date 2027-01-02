---
title: Local history and file operations
---

# Local history and file operations

Two core services protect work that Git does not: **local history** keeps private copies of files as they are opened, saved, reloaded or deleted, and **resource transactions** run file and folder operations as checked, ordered, undoable steps. Both live in `ide-core` (`history.rs`, `resources.rs`); the WebView shows them in the *Local History* side bar and the Explorer. Design: proposed [ADR 0032](../adr/0032-local-history-and-resource-transactions.md).

## Local history

Local history is **off until the user turns it on** for a workspace folder (Local History panel, *Keep local copies*). The choice is stored in the user's configuration directory, never in the workspace.

```mermaid
flowchart LR
  O[Open, save, reload, replace by a change] -->|text of the buffer| Q[History queue]
  D[Delete] -->|copy taken before the delete| Q
  Q -->|one job at a time| S[(Private store)]
  S -->|list, read| P[Local History panel]
  P -->|Restore| R[Review]
  R -->|reviewed change, unsaved| E[Editor]
```

| Moment | Label |
|---|---|
| A file opens | `Opened` |
| A save finishes | `Saved` |
| A reload replaces the buffer | `Before reload` or `Unsaved changes replaced by reload` |
| A multi-file change edits an open document | `Before: <title>` |
| A file or folder is deleted through the IDE | `Deleted` |

A copy identical to the newest one is not stored again.

**Where and how.** Copies are written to `<config>/history/files/<key>/` with folders `0700` and files `0600`. A key is a hash of the path; a rename through the IDE keeps the file's copies under its new path, and a deleted file stays listed under *Deleted Files* until its copies expire or are cleared.

**What is never copied.** Secret and credential files (`.env`, keys, certificates, the same rules as AI sharing), generated and dependency folders, and the user's `[history] exclude` patterns. Copies are never uploaded and are not part of any AI context.

**Bounds** (`[history]` in `settings.toml`): copies older than `max_age_days` (30), more than `max_entries_per_file` (50) per file, files over `max_file_kib` (2048) and a store over `max_total_mib` (256) are pruned, oldest first. At most four copies are held in memory for comparison.

**Compare and restore.** *Compare* shows a copy beside the editor (read-only diff). *Restore…* opens the ordinary review: an open document is replaced as one undoable change at its current revision, a closed file is checked against the content read for the review, and a deleted file comes back as a new unsaved file. Nothing is written until the user saves.

**Clear.** *Clear History…* removes the copies of the folder's files after a confirmation. Turning history off keeps existing copies until cleared.

## Resource transactions

Explorer *Duplicate*, *Move To…*, *Copy To…* and language-server renames that move or delete files go through `Ide::apply_resources`. A transaction is a list of steps: create file, create folder, move, copy, delete.

```mermaid
sequenceDiagram
  participant UI as Page or review
  participant Core as Owner thread
  participant W as Worker
  UI->>Core: steps
  Core->>Core: preview (simulated in order)
  Core->>W: steps with the version each saw
  W->>W: re-check, run one by one
  W-->>Core: completed steps, failure if any
  Core->>Core: documents and history follow
  Core-->>UI: historyChanged
```

**Checked first, as a whole.** The preview simulates the steps in order, so a step may use a folder an earlier step creates but not a path an earlier step removed. Nothing is ever overwritten. Paths must stay inside a workspace folder and roots cannot be moved or deleted. Links are moved as links and never followed by a copy.

**Unsaved work.** Moving a file with unsaved edits is allowed: its buffer follows, edits kept. Copying one is refused (the copy would miss the edits). Deleting one asks first, as before.

**On the worker.** Each step checks again that its source is the version the preview saw (kind, size, modification time); a change in between fails that step. When a step fails, completed steps stay done and are reported (*step 2 of 3 failed: …; 1 step(s) done; you can undo them*). A failing folder copy removes what it had created.

**Undo** (Local History panel, *File Operations*) reverses completed steps newest first, each only if what it made is unchanged: a created file with other content, or a folder that gained entries, is left alone and the undo stops there. Undo refuses if it would remove a file with unsaved edits. A file of up to 16 MiB that was deleted as part of a proposal comes back, while this session lasts and as long as all such content together stays under 64 MiB. Any other deletion is not undone from disk; local history keeps a copy of deleted files when it is on.

The last 32 transactions are kept; each has at most 1000 steps, a copy at most 10 000 entries and 512 MiB.

## Language-server resource edits

Servers are told the IDE supports `create`, `rename` and `delete` resource operations. A `WorkspaceEdit` with them becomes one proposal with text edits and file operations; the review lists the operations after the edits. On *Apply* (the one commit function, [ADR 0058](../adr/0058-unified-proposals.md)):

1. The operations are checked again against what the review showed.
2. The text edits are applied (an edit to a file that a rename moves is applied before the move).
3. A journal entry is written to the recovery store, then the operations start as one resource transaction (created, then moved and copied, then deleted, unless two touch the same path). If they cannot start, the text edits are undone.
4. If an operation fails, the rest do not run. What was done is rolled back, newest first, where it is unchanged, and the text edits are undone. Each operation is reported as applied, not applied, rolled back or not rolled back.

A change interrupted by a crash is listed at the next start (*Edit > Review Interrupted Changes…*). The person chooses to roll it back or keep it.

An overwriting rename is refused. Proposals with file operations can only be applied after a review. Proposals from agents and extensions are submitted as data and approved by the person; see [shared contracts](./platform/shared-contracts.md#as-built-pf-008).

## Refactoring transactions

Refactorings (P4-013, [ADR 0105](../adr/0105-workspace-refactoring-transactions.md)) are proposals with a kind: *semantic* (a language server's rename or code action) or *textual* (replace in files). They use the engine above, with four additions.

**Preview and approval.** A refactoring opens the *Refactoring Preview* in the bottom dock: the files and changes, each included or left out, the symbols renamed, the file operations, and an *Open Diff* per file that compares it with the proposed text in the editor area. Edits into ignored, excluded (such as `node_modules`) or generated files, and deletions, need an explicit *Apply Anyway* in the shared confirmation; the core refuses the commit without it. A textual change across several files is confirmed the same way.

**Project selection.** While a project has an explicitly selected configuration, target or interpreter that its language server does not apply, Rename and code actions in it are refused, and a semantic proposal made before the selection is refused at preview and commit.

**Undo and redo.** *Edit > Undo Last Multi-File Change* and *Redo Last Multi-File Change* work across every file of the change, as long as none was edited since. `Ide::undo_change` finds the file operations that were linked to the text and undoes both in one step. File operations cannot be redone, so such a change leaves the list of what can be.

**Saving as one change.** *Edit > Save Last Multi-File Change* writes the change on a worker:

```mermaid
flowchart LR
  P[Prepare: check each file, copy old and new into the journal] --> J[Journal flushed]
  J --> W[Replace each file atomically if unchanged]
  W -->|all written| D[Remove journal]
  W -->|failure or cancel| R[Put back written files, newest first, if unchanged]
  R --> D
  W -.->|crash| I[Next start: roll back, complete or keep]
```

Nothing is written when a file changed on disk or cannot be read. *Cancel Saving Multi-File Change* stops before the next file and puts back what was written. After a crash, *Review Interrupted Changes…* offers **Roll Back** (every file holding the new content gets the old one), **Complete** (every file still holding the old content gets the new one) and **Keep as Is**. A file that is neither version is left and reported. Buffers are never changed by a save, a rollback or a recovery, so unsaved work is never lost.

:::info
True atomicity across files is impossible on common file systems. The guarantee is that after any failure the workspace is fully changed or brought back by one action.
:::

Bounds: 4 saves at once, 256 MiB copied per save (larger changes are refused: save file by file), 32 changes kept for undo and 32 for redo.

## Limits

- History captures whole-file copies at the moments above, not every keystroke.
- A deleted file's copy is taken just before the delete, from the buffer if open; a file deleted outside the IDE keeps only earlier copies.
- A multi-file save is journalled but not atomic: see refactoring transactions above.
- File operations are not atomic across steps. Explorer operations report the completed part and let you undo it. A proposal's operations roll back on failure where safe. Only a proposal's deletions are undone from disk, within the limits above and not after a crash; local history keeps a copy when it is on.
- Both frontends take copies through the shared core. The native workbench (the default desktop IDE since 2026-12-17) has its own Local History view (NF-012) and the Explorer commands; see [ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md).
