# 004 — Local history and extended document transactions

Priority: P1. Depends: 002, 003.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 004 and global invariants. Skills: security,rust-engineering,integration-testing,concurrency-testing. Inspect starting points (not exhaustive): ide-core documents/fsio/recovery/transactions; ide-text; bridge; WebView Review/DiffView.

## Implementation requirements

Bounded local history independent of Git: significant edit/save snapshots, timestamp/label, side-by-side revision comparison, reviewable restore, supported deleted/renamed file recovery, workspace opt-in/retention/size/clear controls; private local storage, default sensitive-file exclusion, no upload. Extend shared transaction model for create/move/copy/duplicate/rename/delete and reviewed semantic resource edits; exact revision and disk version, path/ownership checks, unsaved protection, no silent overwrite, report partial disk failures and recover/undo where possible. Preserve Rust as text/undo authority and existing save semantics.

## Acceptance and tests

Exercise local restore without repository, history bounds/secret exclusion, conflicting disk edit, reviewed multi-file change and undo, rename/delete with unsaved buffers, failure midway and explicit recovery.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.
