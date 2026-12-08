# 019 — Advanced shared debugger

Priority: P1/P2. Depends: 005, 014, 015, 016, 017, 018.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 019 and global invariants. Skills: architecture,security,concurrency-testing,integration-testing. Inspect starting points (not exhaustive): ide-debug; ide-process; ide-core debugger/session; WebView DebugPanel/debugModel/editor/debugView.

## Implementation requirements

Shared DAP capabilities: conditional/hit-count/function/data breakpoints and logpoints, exception filters, launch/attach, evaluation, pin/inline observed vars, expandable collections, watches, threads/processes/async stack traces where supported, persistent breakpoints/configs, concurrent sessions and compound debug, session console, source mapping/dependency navigation. Native P2 registers, bounded read-only memory, disassembly/mixed view, supported hot reload/hot swap and runtime exceptions/async. Per session adapter/tree/state/cancel/budget, no cross-session termination. Negotiate capabilities; explicit eval is side-effect-capable and separate from prediction; trust and attach scope, no fake support. Integrate actual JVM, Node/browser and native adapters plus existing Rust/C#/Python.

## Acceptance and tests

Fake DAP capability and multi-session isolation, late events after resume/stop, conditional/logpoint and attach fixture, bounded memory/read errors, compound cleanup, real representative sessions in six ecosystems; record OS/provider gaps and approved P2 deferrals.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.
