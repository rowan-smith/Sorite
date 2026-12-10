# 0039: Conflicts are merged in one shared editor for every provider; Git submodules and worktrees stay Git operations

- Status: Accepted by the owner on 2026-12-10 at the Phase 3 013E checkpoint.
- Date: 2026-12-09
- Builds on [0034](./0034-provider-neutral-version-control.md), [0036](./0036-shared-diff-and-git-staging.md), [0037](./0037-shared-vcs-operation-framework.md) and [0038](./0038-shared-history-and-annotations.md); Phase 3 task 010

## Context

Task 010 needs a three-way merge editor that works for any provider: base, ours and theirs labelled for the operation in progress, an editable result, conflict navigation, taking either side or both, manual edits with undo, and a check before the file is marked resolved through the provider. Git must label merge, rebase and cherry-pick correctly. Git also needs submodules (state, init, update, sync, add, remove, recursion) and linked worktrees (list, add, open, remove, branches already checked out) without making either part of the shared contract.

## Decision

- **One shared capability, `conflicts`** (contract `sorite.vcs.conflicts`): `VcsProvider::conflict` returns a `ConflictInfo` (operation and kind labels, the sides present with their own labels and content, and an opaque token); `resolve_conflict` takes that token back. The provider refuses with `Stale` when the token no longer matches (another tool resolved it, the operation moved on), and the core reloads.
- **The result is the editor's document.** The merge pane shows the sides read-only above the file's own tab; taking a side, both or the base is one undoable edit through the same transaction path as any other edit, keyed to the document revision it was computed for (a stale revision is refused). Manual edits need nothing special.
- **Blocks come from the text, not from the provider.** `ide_vcs::merge` parses diff3-style marker blocks from the current text and recomputes them when the document changes; its own line merge (`merge`, Git's rules: touching or overlapping changes conflict) supplies *Merge Automatically* when a provider gives a base but wrote no markers, and the side highlights.
- **Resolve is validated twice.** The core refuses while the document is unsaved or has marker lines; on its worker it re-reads the file, refuses if the disk differs from the buffer or still has markers, then calls the provider. Git records the saved file with its staging apply (`add`), which refuses converted paths, and a deletion as a deletion.
- **Git labels sides by operation.** Merge: ours is the current branch, theirs the merged branch from `MERGE_MSG`; rebase: ours is the upstream being rebased onto, theirs is the commit being replayed; cherry-pick and revert name the commit. The kind (modified by both, deleted by us, and so on) comes from the stages present.
- **Submodules and worktrees are Git operations** in the framework of ADR 0037, not shared concepts. Each initialised submodule and linked worktree is its own repository in the registry with its own status, staging, history and annotations. Nothing is initialised or updated on open; update needs network consent, removal is destructive and confirmed, and adding a worktree refuses a branch checked out elsewhere (as `git.switch` now does). A provider may name **related folders** (Git: its worktrees); the page can add only those to the workspace.

## Consequences

- The synthetic test provider resolves a conflict through the same editor, with no Git concepts.
- Git's markers and Sorite's line merge can group hunks differently (Git may join nearby hunks into one block); the blocks the user acts on are always Git's, and side highlights appear only when the counts agree.
- Non-textual conflicts (binary content, or a side that deleted the file) show what each side holds, with no automatic merge; the user saves the content they want (or deletes the file) and marks it resolved, and the provider records exactly that.
- Submodule update and add contact remotes with the user's Git and its configuration, so they need the folder's execution permission and network consent.

## Alternatives considered

- **A separate result buffer that replaces the file on resolve.** Loses the document's undo, language features and recovery; rejected.
- **Let the provider compute blocks.** Ties block structure to Git; any provider that writes markers works with the shared parser.
- **Submodules and worktrees as shared concepts.** No other planned provider has them in this form; kept Git-only per ADR 0034.

## Validation

`crates/ide-vcs/tests/conflicts.rs`, `tests/modules.rs`, `merge.rs` unit tests, `crates/ide-core/tests/vcs_merge.rs` (synthetic and Git), the session-host bridge test in `apps/desktop-web/src-tauri/tests/vcs.rs`, `tests/merge.test.ts` and a scripted real-app check under Xvfb. See the [validation ledger](../roadmap/phase-3-validation.md#010--shared-three-way-merge-git-submodules-and-worktrees).
