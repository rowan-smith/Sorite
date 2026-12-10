# 0032: Local history and checked resource transactions

- Status: Accepted by the owner on 2026-12-10 at the Phase 3 013E checkpoint.
- Date: 2026-12-09
- Builds on [0010](./0010-safe-document-persistence.md) (safe saves) and [0031](./0031-shared-watcher-and-ignore-service.md); Phase 3 task 004

## Context

Work could be lost between Git commits: a reload, a mistaken restore or a delete removed the only copy. File operations (rename, delete) were single steps with no undo, moves and copies did not exist, and language servers were told not to send file renames, so renaming a module left the file name behind. Phase 3 needs recovery that does not depend on Git and file operations that are as safe as text edits.

## Decision

**Local history in the core, opt-in per folder.** `ide_core::history` stores whole-file copies at significant moments (open, save, reload, a reviewed change, delete) in a private folder of the user's configuration directory. It is off until the user turns it on for a workspace folder; secret and generated files are never copied; age, count, file size and total size are bounded; nothing is uploaded or shared with AI. Restores are ordinary reviewed proposals, so the text and undo authority stays with the core and saves keep their existing semantics.

**Resource transactions.** `ide_core::resources` runs ordered create, move, copy and delete steps. They are simulated before anything changes, never overwrite, protect unsaved buffers, re-check the version each step was planned against on the worker, report completed steps when one fails, and can be undone while what they made is unchanged. Open documents and history follow every completed step.

**Language-server resource edits are reviewed.** `EditProposal` gains `resources`; servers may send `create`, `rename` and `delete`. They are shown in the review with the text edits and run only through `apply_reviewed_with_resources`, text first, then the operations as one transaction; if the operations cannot start, the text edits are undone.

## Consequences

- Deleted and overwritten files can be recovered without Git when history is on.
- Explorer gains duplicate, move and copy; every file operation is listed and undoable.
- Module renames from rust-analyzer and similar servers now move files.
- A copy of file contents exists outside the workspace (private permissions; opt-in; cleared by the user). This is stated in the panel.
- File operations are not atomic across steps; a partial result is shown and undoable rather than rolled back automatically.

## Alternatives considered

- **History on by default.** More recovery, but writes copies of every opened file outside the workspace without asking; rejected for privacy.
- **Keystroke-level history.** Large and noisy; the undo stack already covers this within a session, and recovery files cover crashes.
- **Automatic rollback of a failed transaction.** Rolling back can itself fail and hide what happened; reporting and offering undo is clearer.
- **Using the platform trash.** Not available or consistent everywhere (headless Linux, network folders); may be added later as an option.
