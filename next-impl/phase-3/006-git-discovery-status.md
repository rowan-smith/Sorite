# 006 — Git repository discovery, status and ignore integration

Priority: P0. Depends: 002, 003, 005.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 006 and global invariants. Skills: architecture,security,performance,integration-testing. Inspect starting points (not exhaustive): ide-core workspace/permissions/background; ide-process; provider registry; WebView Explorer; candidate ide-vcs.

## Implementation requirements

Shared Git subsystem (evaluate Git CLI, gix, alternatives and licenses; hybrid is candidate only). Identify root/nested repos, submodules (including uninitialised), linked worktrees, .git directory/pointer, detached HEAD, read-only bare inspection; distinguish working tree/common repo storage/submodule and actual owner. Lazy repository activation, incremental refresh through watcher, bounded cache and cancellation. Status staged/unstaged/untracked/ignored/conflicted, renamed/deleted and explorer indicators; explain matching ignore file/pattern, navigate and propose ignore rule; reveal ignored. Real Git semantics including tracked matching patterns and nested repository boundaries. Read-only operations must not execute hooks, external diff/textconv, filters, credential/remote helpers, signing or malicious repo config; document threat model and trusted invocation policy.

## Acceptance and tests

Real local Git fixtures including nested repo, pointer files, bare repo, submodule and worktree; compare status and git check-ignore with shared matcher; malicious repo config/helper sentinel stays unexecuted during read; close/revoke/root removal cleanup.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.
