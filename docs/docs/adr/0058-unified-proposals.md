# 0058: One plain-data proposal model for text and file changes

- Status: Accepted by the owner on 2026-12-10, subject to the clarifications recorded at the end of this record
- Date: 2026-12-09
- Builds on [0016](./0016-shared-edit-transactions.md) and [0032](./0032-local-history-and-resource-transactions.md); audit findings D-6, A-5; specification: [shared contracts](../architecture/platform/shared-contracts.md#8-transactional-workspace-modifications)

## Context

Every non-typing change goes through review: text edits as an `EditProposal` with preflight, per-document undo and a journal; file operations as a separate resource transaction with the same kind of checks. This is the right write path for extensions and AI. Three things stop it being a shared contract: the proposal type is built with LSP types inside the core, text and file changes cannot be reviewed as one unit, and the source of a proposal is one of three fixed kinds.

## Decision

- `Proposal` becomes Sorite's own serialisable type in `ide-contracts`: a title, a source, an explanation, evidence and a list of changes.
- A change is a text edit against an expected revision or file version, or a file operation (create, create folder, move, copy, delete) against an expected file version. One proposal may mix them.
- Paths are a root id and a relative path.
- The source is a caller identity, so reviews show which extension or agent proposed a change.
- LSP workspace edits are converted at the LSP edge; `lsp_types` is no longer part of the core's public proposal types.
- The two existing engines keep their checks and run under one preflight. Review before apply, one undo step per document, the journal, no automatic save and no promise of atomicity across files on disk are unchanged.

## Alternatives considered

- **Keep LSP types as the model.** No conversion; ties the core's contract to one protocol and cannot express file operations with Sorite's version checks.
- **Two proposal kinds forever.** No work; a refactoring that renames a file needs two reviews.
- **Atomic multi-file commits on disk.** Out of scope and not needed for extensibility.

## Consequences

- One reviewed unit for any change, from any caller.
- The proposal can cross a process, sandbox or network boundary.
- One conversion at the LSP edge, which already happens today.

## Validation

Package PF-008: existing transaction and resource tests pass unchanged; a mixed proposal (rename a file and update its references) applies and undoes as one unit; stale-revision and changed-file cases are refused as today.

## Owner clarifications (2026-12-10)

The owner accepted this record with the following requirements. They are part of the decision.

A proposal that mixes text edits and filesystem operations is **not atomic**, because no supported filesystem offers a transaction across several paths. This record does not claim otherwise. It defines:

- **Ordering.** A fixed, documented order: validate everything; journal the intent; create directories and new files; apply moves and copies; apply text edits to open documents in memory as one undo group; write changed closed files through a temporary file and an atomic rename per file; apply deletions last (to the recovery area where local history is enabled). Within a kind, operations apply in the order given.
- **What is atomic.** Each single file replacement (temporary file plus rename) and the in-memory text edits as one group. Nothing wider.
- **Partial failure.** On the first failure the commit stops. The outcome reports, per operation: applied, not applied, or rolled back. The proposal is never reported as succeeded.
- **Rollback where possible.** Completed steps are undone in reverse order from the journal: restore replaced files from their saved prior content, move back, remove created files that are unchanged since creation, restore deletions from the recovery area. A step that cannot be undone (the file changed underneath, permissions, a full disk) is reported as such and left as it is. Rollback never overwrites content that changed after the step ran.
- **Journalling.** Before the first filesystem step, a bounded journal entry is written to the session's recovery store: proposal id, ordered operations, prior content or its location for each replaced or deleted file, and progress markers after each step.
- **Recovery.** At the next start an unfinished journal entry is shown to the user as an interrupted change, with the state of each operation and the choices to finish rolling back, keep the result, or inspect. Nothing is replayed or rolled back automatically without the user.
- **Undo.** A fully committed mixed proposal is undoable as one user step, implemented by the same reverse path and subject to the same checks.
- **Remote targets** change none of this except that each step can also fail with a disconnection; the journal lives with the host that owns the files.

## Implementation note (PF-008)

These rules are as built in PF-008, with two clarifications; see [shared contracts](../architecture/platform/shared-contracts.md#as-built-pf-008).

- **Closed files.** A commit never writes a closed file's text: it opens the file as an unsaved buffer, as before. So the "replace closed files" step has nothing to do.
- **Deletions.** A deletion keeps its local-history copy where history is on, and is never undone from disk by a rollback; it is reported as not rolled back.

The interrupted-change choices exist in the core and show a notice at start. A view for them in the workbenches is listed in the limitations.

## Stage B checkpoint (2026-12-11)

The owner accepted the proposal architecture as delivered (PF-008), and made two capabilities requirements before any destructive extension proposal or mature cross-project refactoring is offered: **recoverable file deletion** (a deleted file can be brought back, not only its open buffer) and **complete rollback** (every step of a committed proposal, including deletions, can be undone). Until both exist, proposals from extensions may not delete, and cross-project refactoring stays limited to what the journal can roll back today.
