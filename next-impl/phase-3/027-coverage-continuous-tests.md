# 027 — Coverage and opt-in continuous testing

Priority: P1/P2. Depends: 003, 026.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 027 and global invariants. Skills: language-intelligence,performance,integration-testing. Inspect starting points (not exhaustive): testing service; provider adapters; WebView coverage panel/editor decorations.

## Implementation requirements

Shared line/branch/function coverage when reported, covered/uncovered editor markers, project/file summary, run comparison, stale source indicator and standard report import, use existing ecosystem tools. P2 continuous testing opt-in only, relevant file events/debounce/dependency selection/bounded scheduling/cancel, no default background execution.

## Acceptance and tests

Real coverage workflow for six ecosystems with known hit/miss and stale revisions, malformed/large report, no background run without opt-in; continuous test cancellation/debounce and explicit P2 status.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). This package introduces or extends a capability contract, so: the contract has a provider trait and a registry following ADR 0051; the first-party implementation registers through it; a synthetic second registrant is used in tests; views and status items are registered in the presentation registry; state changes are reported as invalidations (ADR 0052), never by a new fingerprint; commands are registered with handlers; every provider method declares an access class, and the caller's restrictions hold through nested calls (ADR 0053); writes go through the unified proposal (ADR 0058); new state lives in a subsystem that owns it (ADR 0054). Nothing contributed runs on the typing or rendering path. Load the platform-contracts skill. Depends on Phase 3A Stage C (PF-016 accepted).

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. The view is built once, natively, on the unified shell (after UI-008 and NF-018); the WebView workbench is not extended. **Place: coverage as editor gutter and text decorations from tokens, with a summary in the Tests tool window (U8).** Continuous testing shows as contextual status-bar progress only while it runs (U17), and can be paused from there.
