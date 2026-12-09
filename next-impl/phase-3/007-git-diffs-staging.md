# 007 — Shared diffs and change decorations; Git staging

Priority: P0/P1. Depends: 004, 006.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 007 and global invariants. Skills: security,performance,integration-testing. Inspect starting points (not exhaustive): Git service; ide-core decoration/transaction APIs; WebView editor/decorations.ts, DiffView.tsx, Explorer.tsx.

## Implementation requirements

Provider-neutral diff infrastructure: a provider supplies the base content of a file for a revision (or the working copy's base) and the core computes diffs, gutter indicators, change navigation and inline preview the same way for every provider, unified and side-by-side, binary summary. Clearly distinguish unsaved editor buffer vs on-disk state vs the provider's base. Git provider adds HEAD/index/working tree/branch/commit comparisons and granular staging: stage/unstage file and individual hunks/supported line selections; ensure selected hunk still belongs to exact repo/index/file revision and reject stale patch. Staging is a Git capability, never a common concept; providers without it show no staging UI. Bound large diff computation/output and virtualise rendering. No external diff or arbitrary execution for inspection; mutation permission and review, no accidental staging of unsaved contents.

## Acceptance and tests

Real repository with staged plus unstaged edits, partial hunk and line staging, rename/binary, dirty editor, changed index during preview and diff cancellation; verify exact resulting index and worktree. Synthetic provider shows gutter changes and diffs through the same path with no staging commands.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.
