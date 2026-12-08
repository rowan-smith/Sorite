# 003 — Shared filesystem monitoring, exclusions and incremental search

Priority: P0/P1. Depends: 002.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 003 and global invariants. Skills: architecture,security,performance,concurrency-testing,property-based-testing. Inspect starting points (not exhaustive): ide-core workspace/background/documents/search; ide-languages provider/snapshot; ide-ai context; WebView Explorer/SearchView.

## Implementation requirements

Single bounded filesystem event service for documents, expanded directories, manifests, Git index/metadata, generated artifacts, dependencies, schemas, EditorConfig and ignore files; coalesce/debounce, overflow/rescan reconciliation, subscription budgets, native watcher plus fallback, don't indiscriminately traverse generated directories or external links. Shared repository-aware ignore and exclusion service: root/nested .gitignore, .git/info/exclude, configured global excludes; ordering/precedence, anchoring, directory patterns, glob/**, negation, escapes/whitespace, case behavior, excluded-parent reinclusion limitation, submodule/worktree boundaries; invalidate on rule changes. Distinguish Git ignore, tracked status, indexing exclusions and AI privacy, not a security boundary. Reveal/open ignored files explicitly; tracked matching files remain tracked. Consumer-specific policies and scoped manifest access. Search unsaved canonical documents, include/exclude and include ignored override, cancellable streaming file/symbol navigation, incremental indexing only if justified, reuse provider indexes, artifact/dependency search when available. No vector DB requirement.

## Acceptance and tests

Temporary tree with nested ignore, negation, whitespace, case, tracked ignored path, overflow, rename/delete, external link, dirty buffer and root removal. Compare ignore decisions against real Git in 006; prove consumers share matcher and respect separate privacy controls.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.
