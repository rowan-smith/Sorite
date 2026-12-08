# 002 — Multi-root workspace ownership and trust

Priority: P0/P1. Depends: 001.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 002 and global invariants. Skills: architecture,security,integration-testing,concurrency-testing. Inspect starting points (not exhaustive): ide-core workspace/session/config/trust/documents; ide-languages provider registry; session-host contracts; WebView Explorer.

## Implementation requirements

Introduce stable workspace, root, project and document identities; add/remove/reorder roots and persist saved multi-root workspace definitions. Canonical path resolution and deterministic overlapping root ownership, links/case/junction handling; distinguish project owner and root. Per-root execution and sharing decisions, revocation epochs and explicit authorization for crossing roots; unrelated or explicitly denied roots never inherit another root's authority. Route LSP, tasks, debug, Git, search, AI and later providers to actual owner; cancel and unload only removed root resources. Preserve one canonical document per identity. Root changes and saved-workspace loading remain bounded and asynchronous; old single-folder settings migrate.

## Acceptance and tests

Fixture with overlapping/aliased roots, unrelated roots and nested deny, mixed languages, removed root in flight, same document opened twice, corrupt saved workspace and reopening; prove no cross-root execution or sharing.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.
