# 032 — .NET and JVM profiling

Priority: P1/P2. Depends: 014, 017, 031.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 032 and global invariants. Skills: performance,security,integration-testing. Inspect starting points (not exhaustive): profiling providers; .NET and Java modules; profiler UI.

## Implementation requirements

Evaluate EventPipe/dotnet-trace/dotnet-counters and Java Flight Recorder or equivalent. Actual capture, parse, shared CPU hotspots/call trees/flame graph/source navigation and cleanup for both. P2 allocation/heap/GC/thread/counters where supported, mark missing capability; no claims based only on invoking command or opening raw file.

## Acceptance and tests

Run managed fixture with known hot method for each runtime, capture and navigate actual hotspot, cancel and delete capture, unavailable runtime/tool, sensitive capture sharing denied.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. The view is built once, natively, on the unified shell (after UI-008 and NF-018); the WebView workbench is not extended. **Place: profiling sessions in the bottom dock; flame graphs and reports as editor-workspace tabs (U14, U8).** Profile is a configuration type or action of the run controls contributed by the provider, not a fixed toolbar button. Uses the shared table and tree; capture progress goes through the notification service.
