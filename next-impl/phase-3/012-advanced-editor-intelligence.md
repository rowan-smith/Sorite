# 012 — Advanced semantic intelligence, refactoring and inspections

Priority: P1. Depends: 004, 005, 011.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 012 and global invariants. Skills: language-intelligence,security,integration-testing,performance. Inspect starting points (not exhaustive): ide-languages LSP/semantic providers; ide-core session/transactions; WebView editor/semantics.ts, decorations.ts, Problems/Locations/Review.

## Implementation requirements

Negotiate semantic tokens, inlay hints, CodeLens, document/workspace symbols, outline, breadcrumbs, sticky scroll, folding/bracket matching, all search matches, occurrence and related declarations, call/type hierarchy/implementations/usages. Provider-backed extract variable/function/method/interface, change signature, rename, supported moves/safe delete, imports and unused imports; resource edits through reviewed shared transactions. No fake semantic text replacement. Completion insert/replace ranges, resolve/additional edits, auto imports, linked snippet tabstops/live and surround templates, docs. Language-aware indent/tab width, format on save/range, inspections/severity/profile/suppressions, lint diagnostics, reviewable individual/bulk fixes; bounded background scheduling. Preserve revision/project/service generation and cancellation; commands requested by servers are allowlisted/authorised, never generic execution.

## Acceptance and tests

Fake capability/unsupported tests, Unicode and stale range/refactor cases, resource edit rollback, snippet navigation and undo, semantic token delta/cancel, inspection severity/format on save and real existing providers where advertised. Test no unsupported requests.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.
