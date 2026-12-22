# 0105: Workspace refactoring transactions

- Status: Accepted (2026-12-22, owner, at the P4-015 checkpoint; proposed P4-013, 2026-12-21)
- Date: 2026-12-21
- Builds on: [0016](./0016-shared-edit-transactions.md) (edit transactions), [0032](./0032-local-history-and-resource-transactions.md) (resource transactions), [0058](./0058-unified-proposals.md) (one proposal lifecycle), [0010](./0010-safe-document-persistence.md) (checked saves), [0103](./0103-logical-project-model.md) (project model)

## Context

Every refactoring is a multi-file `EditProposal` committed through the one commit function. Before P4-013 that engine had no redo, said nothing about which kind of change it was, and saved a multi-file change one file at a time: a failure half-way left some files written and some not, with nothing to recover from after a crash. Navigation already follows a project's explicitly selected configuration only where the language server applies it (P4-011); a refactoring computed under the server's default could break the configuration the person chose.

## Decision

1. **No parallel mechanism.** A refactoring is an `EditProposal` with a `kind`: `Semantic` (a language server's rename or code action), `Textual` (matched by text: replace in files, textual fallbacks) or `General` (everything else). Preflight, preview, commit and undo stay the shared engine's. Textual changes are labelled as such in every preview and never merge with semantic ones.
2. **Context.** A semantic refactoring touching a project with an explicit configuration, target or interpreter selection that its server does not apply is refused when asked for (Rename, code actions) and again in the preflight (preview and commit), so a proposal made before the selection cannot be committed after it. Formatting and navigation are not refused; navigation results stay labelled.
3. **Approval in the host.** Edits into files ignored by version control, inside indexing exclusions or generated, and file deletions, need the person's explicit approval, passed with the commit (`commit_refactoring`); any other commit path refuses such a refactoring. Files outside the open folders and read-only dependency sources stay refused outright. A textual change across several files is confirmed in the native frontend's shared modal as well.
4. **Undo and redo.** Undoing a transaction keeps it on a redo list. Redo applies it again only if no touched document changed since (documents the undo closed are opened again from disk and must still be the version read). Undoing a newer transaction makes the older one undoable again, and redo in order restores newer undone ones. A new transaction clears the redo list.
5. **Disk: journalled, one action to recover.** Saving a transaction runs on a worker: every file is checked against the version its document saw, both versions are copied into the private change journal, and the journal entry is flushed before any file is replaced. Each file is then replaced atomically (ADR 0010) only if it is still the prepared version. On the first failure or a cancellation, the written files are put back newest first, each only if it still holds what was written. After a crash the entry is listed at the next start, and the person rolls back, completes or keeps it; a file that is neither journalled version is never touched. Buffers are never changed by any of this.
6. **Bounds.** At most 4 journalled saves at once and 256 MiB copied per save (larger changes are refused: save file by file); 32 transactions kept for undo and 32 for redo; 4 MiB of inserted text kept per transaction to redo files that undo closed (beyond that those documents stay open instead). Interrupted entries offered at start: 32.

## Consequences

- True cross-file atomicity is still impossible on common file systems. The guarantee is: after any failure the workspace is fully changed, or brought back by one action; a file changed by someone else during the save is reported, not overwritten.
- The journal doubles disk writes for a save (copies are flushed); it lives in the private recovery store and is removed when the save ends.
- The WebView workbench (frozen) cannot ask for approvals: refactorings that need one are refused there with the reason.
- Selections are never passed to servers yet, so in projects with an explicit selection, semantic refactorings are unavailable until a server honours it or the selection is cleared.

## Alternatives considered

- **Write the new content next to each file, then rename all.** Still not atomic across files, and leaves stray files in the workspace after a crash. Rejected for copies in the private journal.
- **Replay the journal automatically at start.** Rejected: the person may have edited files since; nothing is rolled back or completed without them (as for ADR 0058 resource journals).
- **Approval as a frontend-only dialog.** Rejected: the host enforces permissions (AGENTS.md); a frontend could skip it.
