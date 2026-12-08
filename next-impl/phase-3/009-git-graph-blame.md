# 009 — Git tree viewer, commit history and blame

Priority: P1. Depends: 006, 007, 008.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 009 and global invariants. Skills: performance,language-intelligence,integration-testing,accessibility-testing. Inspect starting points (not exhaustive): Git subsystem; virtual document/navigation; WebView history and editor decorations.

## Implementation requirements

Interactive commit DAG with branch/merge relationships, local/remote refs and tags, author/date/message/id, filtering/search, commit details/changed files, file/directory history, comparisons and historical content navigation, repository switching/context commands. Paginate/virtualise, preserve graph lanes across pages, no entire history load. Git blame per-line gutter/inline annotations with author/time/commit/message, link to diff/graph, selected revision historical blame; mark uncommitted/unsaved lines accurately, lazily calculate/cancel and bound caches.

## Acceptance and tests

Real merge DAG, pagination/filter, renamed file history, detached HEAD and multiple repos, blame against Git including unsaved edits and historical revision; accessibility keyboard navigation and bounded large-history fixture.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.
