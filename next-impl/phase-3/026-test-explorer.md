# 026 — Shared test discovery and explorer

Priority: P1. Depends: 005, 014, 015, 016, 017, 018, 019.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 026 and global invariants. Skills: architecture,integration-testing,security. Inspect starting points (not exhaustive): ide-core tasks; ide-languages test providers; ide-debug; candidate ide-test; WebView.

## Implementation requirements

Unified project/suite/test hierarchy, search/filter, run/debug individual/selected/all, rerun failures/cancel, passed/failed/skipped/errored/unknown, messages/stack/source/duration/history bounds, gutter run/debug. Static discovery where possible; dynamic discovery trust/execution. Cargo, .NET, unittest/pytest, JUnit, Jest/Vitest, GoogleTest/Catch2/CTest; reuse task parsers and debugger configs, no inference of results merely from exit status.

## Acceptance and tests

Real tests for each ecosystem including pass/fail/skip, discover/run single/debug representative, cancel/failed rerun, stale source, nested root and trust refusal, bounded history.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). This package introduces or extends a capability contract, so: the contract has a provider trait and a registry following ADR 0051; the first-party implementation registers through it; a synthetic second registrant is used in tests; views and status items are registered in the presentation registry; state changes are reported as invalidations (ADR 0052), never by a new fingerprint; commands are registered with handlers; every provider method declares an access class, and the caller's restrictions hold through nested calls (ADR 0053); writes go through the unified proposal (ADR 0058); new state lives in a subsystem that owns it (ADR 0054). Nothing contributed runs on the typing or rendering path. Load the platform-contracts skill. Depends on Phase 3A Stage C (PF-016 accepted).

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. The view is built once, natively, on the unified shell (after UI-008 and NF-018); the WebView workbench is not extended. **Place: a registered left tool window (Tests), on the bar only when a test provider exists; results and output in the bottom dock; run and debug icons in the editor gutter (U6, U14).** Uses the shared virtualised tree; test runs appear as sessions in the Run tool and report outcomes through the notification service.
