# 030 — IDE resource monitor and service controls

Priority: P1. Depends: 003, 006, 019, 021, 026, 028.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 030 and global invariants. Skills: performance,architecture,accessibility-testing. Inspect starting points (not exhaustive): ide-process registry; ide-core jobs; WebView resource panel; H01-H10 metering.

## Implementation requirements

Monitor core/desktop/WebView processes (including web/network/sandbox), language servers, debugger, build/test, terminal descendants, AI/local model, artifact/profiling jobs, indexing/search/watch/schema jobs and cache. CPU, RSS/private/PSS as available, owner/process identity, tree totals, threads, queue/cache sizes, service state, active requests, activation/last use/restarts, AI tokens/cost/latency, budgets; unknown where unmeasurable, avoid double-counting shared memory, document OS differences. Stop/restart/idle unload through lifecycle owners not arbitrary PID. Low-frequency bounded sampling only visible/opt-in; hidden panels no polling. Integrate profiling owner in 031–033.

## Acceptance and tests

Synthetic and actual owned tree accounting, shared memory handling/unknowns, restart/unload correct service, no unrelated kill, hidden panel no sample, measured monitor overhead advisory.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. STOP for independent review after this package; do not continue without approval.

## Amendment 2026-12-09

Include toolchain discovery, downloads and installs among the monitored jobs, and managed installations' disk use among the reported stores.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). The resource monitor reads the per-origin and per-caller counters of the registries (PF-007, PF-009) and the supervised-service status (PF-011) instead of adding its own accounting, registers its view in the presentation registry, and reports per layer as the performance budgets define. It does not pre-empt the separate investigation into language-service memory, indexing and background resource coordination.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. The view is built once, natively, on the unified shell (after UI-008 and NF-018); the WebView workbench is not extended. **Place: a registered right tool window (Resources), hidden by default (U11).** Nothing permanent is added to the status bar; a service in trouble raises a notification with an action that opens the tool window.
