# 031 — Shared profiling, flame graphs and benchmark infrastructure

Priority: P1/P2. Depends: 005, 018, 019, 030.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 031 and global invariants. Skills: architecture,security,performance,integration-testing. Inspect starting points (not exhaustive): ide-process; execution configs; candidate ide-profiler; WebView profiler panel.

## Implementation requirements

Profile launch/attach to approved target, start/stop/cancel, owned processes and bounded capture files/time/output/parser memory, CPU samples/hotspots/call tree/flame graph/source nav/history/comparison/import formats, unknown symbols explicit. Runtime/heap/allocations/GC/thread contention/counters P2 where supported. Benchmark execution and comparison with workload/environment/config metadata, established frameworks, no misleading unequal comparison. Captures sensitive private data, retention/delete/sharing and no automatic upload. Shared typed results and lazy presentation.

## Acceptance and tests

Synthetic known call-tree/flame graph weights, malformed/huge capture, real minimal adapter capture, cancel/cleanup, source nav and invalid symbols, comparable vs incompatible benchmark metadata.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). This package introduces or extends a capability contract, so: the contract has a provider trait and a registry following ADR 0051; the first-party implementation registers through it; a synthetic second registrant is used in tests; views and status items are registered in the presentation registry; state changes are reported as invalidations (ADR 0052), never by a new fingerprint; commands are registered with handlers; every provider method declares an access class, and the caller's restrictions hold through nested calls (ADR 0053); writes go through the unified proposal (ADR 0058); new state lives in a subsystem that owns it (ADR 0054). Nothing contributed runs on the typing or rendering path. Load the platform-contracts skill. Depends on Phase 3A Stage C (PF-016 accepted).

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. The view is built once, natively, on the unified shell (after UI-008 and NF-018); the WebView workbench is not extended. **Place: profiling sessions in the bottom dock; flame graphs and reports as editor-workspace tabs (U14, U8).** Profile is a configuration type or action of the run controls contributed by the provider, not a fixed toolbar button. Uses the shared table and tree; capture progress goes through the notification service.
