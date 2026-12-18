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

**Undo** (Local History panel, *File Operations*) reverses completed steps newest first, each only if what it made is unchanged: a created file with other content, or a folder that gained entries, is left alone and the undo stops there. Undo refuses if it would remove a file with unsaved edits. A deletion is not undone from disk; local history keeps a copy of deleted files when it is on.

The last 32 transactions are kept; each has at most 1000 steps, a copy at most 10 000 entries and 512 MiB.

## Language-server resource edits

Servers are told the IDE supports `create`, `rename` and `delete` resource operations. A `WorkspaceEdit` with them becomes one proposal with text edits and file operations; the review lists the operations after the edits. On *Apply* (the one commit function, [ADR 0058](../adr/0058-unified-proposals.md)):

1. The operations are checked again against what the review showed.
2. The text edits are applied (an edit to a file that a rename moves is applied before the move).
3. A journal entry is written to the recovery store, then the operations start as one resource transaction (created, then moved and copied, then deleted, unless two touch the same path). If they cannot start, the text edits are undone.
4. If an operation fails, the rest do not run. What was done is rolled back, newest first, where it is unchanged, and the text edits are undone. Each operation is reported as applied, not applied, rolled back or not rolled back.

A change interrupted by a crash is listed at the next start. The person chooses to roll it back or keep it.

An overwriting rename is refused. Proposals with file operations can only be applied after a review. Proposals from agents and extensions are submitted as data and approved by the person; see [shared contracts](./platform/shared-contracts.md#as-built-pf-008).

## Limits

- History captures whole-file copies at the moments above, not every keystroke.
- A deleted file's copy is taken just before the delete, from the buffer if open; a file deleted outside the IDE keeps only earlier copies.
- File operations are not atomic across steps. Explorer operations report the completed part and let you undo it. A proposal's operations roll back on failure where safe. A deletion is never undone from disk; local history keeps a copy when it is on.
- Both frontends take copies through the shared core. The native workbench (the default desktop IDE since 2026-12-17) has its own Local History view (NF-012) and the Explorer commands; see [ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md).
