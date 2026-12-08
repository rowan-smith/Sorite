# 032 — .NET and JVM profiling

Priority: P1/P2. Depends: 014, 017, 031.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 032 and global invariants. Skills: performance,security,integration-testing. Inspect starting points (not exhaustive): profiling providers; .NET and Java modules; profiler UI.

## Implementation requirements

Evaluate EventPipe/dotnet-trace/dotnet-counters and Java Flight Recorder or equivalent. Actual capture, parse, shared CPU hotspots/call trees/flame graph/source navigation and cleanup for both. P2 allocation/heap/GC/thread/counters where supported, mark missing capability; no claims based only on invoking command or opening raw file.

## Acceptance and tests

Run managed fixture with known hot method for each runtime, capture and navigate actual hotspot, cancel and delete capture, unavailable runtime/tool, sensitive capture sharing denied.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.
