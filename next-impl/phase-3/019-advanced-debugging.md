# 019 — Advanced shared debugger

Priority: P1/P2. Depends: 005, 014, 015, 016, 017, 018.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 019 and global invariants. Skills: architecture,security,concurrency-testing,integration-testing. Inspect starting points (not exhaustive): ide-debug; ide-process; ide-core debugger/session; WebView DebugPanel/debugModel/editor/debugView.

## Implementation requirements

Shared DAP capabilities: conditional/hit-count/function/data breakpoints and logpoints, exception filters, launch/attach, evaluation, pin/inline observed vars, expandable collections, watches, threads/processes/async stack traces where supported, persistent breakpoints/configs, concurrent sessions and compound debug, session console, source mapping/dependency navigation. Native P2 registers, bounded read-only memory, disassembly/mixed view, supported hot reload/hot swap and runtime exceptions/async. Per session adapter/tree/state/cancel/budget, no cross-session termination. Negotiate capabilities; explicit eval is side-effect-capable and separate from prediction; trust and attach scope, no fake support. Integrate actual JVM, Node/browser and native adapters plus existing Rust/C#/Python.

## Acceptance and tests

Fake DAP capability and multi-session isolation, late events after resume/stop, conditional/logpoint and attach fixture, bounded memory/read errors, compound cleanup, real representative sessions in six ecosystems; record OS/provider gaps and approved P2 deferrals.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). This package introduces or extends a capability contract, so: the contract has a provider trait and a registry following ADR 0051; the first-party implementation registers through it; a synthetic second registrant is used in tests; views and status items are registered in the presentation registry; state changes are reported as invalidations (ADR 0052), never by a new fingerprint; commands are registered with handlers; every provider method declares an access class, and the caller's restrictions hold through nested calls (ADR 0053); writes go through the unified proposal (ADR 0058); new state lives in a subsystem that owns it (ADR 0054). Nothing contributed runs on the typing or rendering path. Load the platform-contracts skill. Depends on Phase 3A Stage C (PF-016 accepted). Run and debug services use the supervised-service policy and carry an execution target (PF-011). AI control of the debugger stays excluded.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. The view is built once, natively, on the unified shell (after UI-008 and NF-018); the WebView workbench is not extended. **Place: the Debugger workspace of the bottom dock (U14).** New capabilities add sections or tabs to that workspace through the shared components; the gutter, inline values, toolbar and dock keep one state.

## Amendment 2026-12-11: run configurations (ADR 0063, amendment 2)

Approved by the owner with ADR 0063. Debug of a run configuration must treat environment variables (including secret references, resolved only when the session starts and never shown or logged), arguments, working folder and toolchain selection the same way Run does, wherever the debug adapter supports them. An option an adapter cannot take is reported clearly in the preview and when the session starts, never silently dropped. Today the preview notes that debug adapters get no environment; this package removes that note where adapters accept one. Several debug sessions and attach also land here (the run session already owns at most one debug session).
