# 033 — Rust, C/C++, Python and JS/TS profiling

Priority: P1/P2. Depends: 015, 016, 017, 031.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 033 and global invariants. Skills: performance,security,integration-testing,cross-platform-testing. Inspect starting points (not exhaustive): profiling providers; Rust/native/Python/JS modules.

## Implementation requirements

Evaluate native perf/platform sampling and symbols for Rust/C/C++, py-spy/cProfile for Python, V8 CPU/heap profiles for JS/TS. Real CPU profiling workflow per ecosystem, shared result import/hotspot/flame/source nav; P2 allocations/heap retention/native memory diagnostics/threads where supported. Respect OS attach privileges, no automatic escalation, meaningful unsupported state; bounded captures and cleanup.

## Acceptance and tests

Four real representative hot-function fixtures, sample/capture and map result, permissions/unsupported tooling, cancellation and cleanup, P2 capabilities explicitly assessed.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.
