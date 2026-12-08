# 026 — Shared test discovery and explorer

Priority: P1. Depends: 005, 014, 015, 016, 017, 018, 019.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 026 and global invariants. Skills: architecture,integration-testing,security. Inspect starting points (not exhaustive): ide-core tasks; ide-languages test providers; ide-debug; candidate ide-test; WebView.

## Implementation requirements

Unified project/suite/test hierarchy, search/filter, run/debug individual/selected/all, rerun failures/cancel, passed/failed/skipped/errored/unknown, messages/stack/source/duration/history bounds, gutter run/debug. Static discovery where possible; dynamic discovery trust/execution. Cargo, .NET, unittest/pytest, JUnit, Jest/Vitest, GoogleTest/Catch2/CTest; reuse task parsers and debugger configs, no inference of results merely from exit status.

## Acceptance and tests

Real tests for each ecosystem including pass/fail/skip, discover/run single/debug representative, cancel/failed rerun, stale source, nested root and trust refusal, bounded history.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.
