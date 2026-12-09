# 009 — Shared history and annotations; Git commit graph

Priority: P1. Depends: 006, 007, 008.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 009 and global invariants. Skills: performance,language-intelligence,integration-testing,accessibility-testing. Inspect starting points (not exhaustive): Git subsystem; virtual document/navigation; WebView history and editor decorations.

## Implementation requirements

Provider-neutral history and annotation: paged revision lists for a repository, file or directory with author/date/message/id, revision details and changed files, comparisons and historical content navigation, repository switching/context commands; per-line annotation (blame) in gutter/inline with author/time/revision/message, link to diff and history, annotation of a selected revision; mark uncommitted/unsaved lines accurately, lazily calculate/cancel and bound caches. Providers declare which of these they support. Git provider adds the interactive commit DAG with branch/merge relationships, local/remote refs and tags, filtering/search; graph lanes preserved across pages; no entire history load. The graph view is a Git capability, not imposed on other providers.

## Acceptance and tests

Real merge DAG, pagination/filter, renamed file history, detached HEAD and multiple repos, blame against Git including unsaved edits and historical revision; accessibility keyboard navigation and bounded large-history fixture. Synthetic provider shows linear history and annotations through the shared views without the graph.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.
