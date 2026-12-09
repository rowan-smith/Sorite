# 010 — Shared three-way merge; Git submodules and worktrees

Priority: P1. Depends: 004, 006, 007, 008, 009.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 010 and global invariants. Skills: security,integration-testing,cross-platform-testing. Inspect starting points (not exhaustive): Git service; ide-core workspace/transactions; WebView Git and merge editor.

## Implementation requirements

Provider-neutral conflict model and three-way merge editor: base/ours/theirs labelled by the provider for the operation in progress plus editable result, conflict navigation/accept either or both where meaningful, manual edits/undo, validate before marking resolved through the provider. Git provider labels sides accurately in merge/rebase/cherry-pick. Git-only: submodules first-class: .gitmodules/metadata, initialised/uninitialised, recorded vs checked-out commit, dirty/detached state, init/update/sync/recursive inspection and updates, add/remove with metadata review, parent/submodule navigation and separate status/stage/history/blame (each submodule is its own repository in the registry). Never auto-init/update on open; explicit network/execution/destructive consent. Worktree list/branch, create/open/remove, detect already checked-out branch and shared vs local state. Use shared file safety and permission boundaries.

## Acceptance and tests

Nested submodules with local remotes, uninitialised and dirty/detached states, recursive update refused until approved, parent gitlink vs submodule staging, linked worktree branch conflicts, three-way merge/rebase/cherry-pick and stale/unsaved conflict protection. Synthetic provider conflict resolved through the shared merge editor.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. STOP for independent review after this package; do not continue without approval.
