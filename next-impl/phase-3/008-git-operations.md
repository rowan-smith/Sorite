# 008 — VCS operation framework; Git repository and branch operations

Priority: P0/P1. Depends: 006, 007.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 008 and global invariants. Skills: security,integration-testing,cross-platform-testing. Inspect starting points (not exhaustive): Git subsystem; ide-process; ide-core command/permissions; WebView workbench.

## Implementation requirements

Shared operation framework for every provider: operation descriptors with target repository, arguments, affected objects and network/destructive impact; preview and explicit confirmation of risky operations; ownership/trust recheck at start; dirty-buffer and external-change protection; supervised argv processes with cancellation, progress, bounded output and secret redaction; refresh through the registry afterwards. Providers contribute their operations as registry commands with capability gating. Git provider operations: initialise/clone; commit/amend, fetch/pull/push, remote configuration and tracking; branch create/switch/rename/delete, merge/rebase including interactive rebase, cherry-pick/revert, stash create/inspect/apply/delete, tag create/inspect, reflog, bisect, continue/abort interrupted operations. Branches, rebase, stash and reflog are Git concepts and stay in the Git provider. Handle hooks/helpers/filters/signing and repository-controlled configuration under execution consent. No automatic force push, destructive reset, clean or discard; don't implement a Git clone of Git.

## Acceptance and tests

Local bare remote and temporary repos, branch/stash/amend/rebase/cherry-pick/bisect success and conflicts/abort, rejected destructive action, remote auth failure/cancel, correct selected repo in a mixed workspace and dirty-buffer protection; no personal credentials. Synthetic provider runs one confirmed operation through the shared framework.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.
