# 020 — Predictive debugging across six ecosystems

Priority: P1. Depends: 017, 019.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 020 and global invariants. Skills: language-intelligence,security,property-based-testing,performance. Inspect starting points (not exhaustive): ide-debug prediction contracts; ide-languages provider-specific semantics; WebView debug decorations.

## Implementation requirements

Maintain deterministic local Rust/C#/Python predictions and add Java, JS/TS and C/C++. Respect runtime type/version, compiler overflow/build flags and semantics; bounded conservative expressions/assignments/branches and safe added operations, unknown at unsupported calls/loops/heap aliasing or uninitialised/undefined/implementation-defined C/C++, JS coercion/getters/proxy/dynamic mutation. No arbitrary evaluation/getter/method/resume/write or model dependence. Verified non-side-effecting runtime inspection only; source revision/suspend generation/session/thread/frame validity, cancel on change, observed vs predicted vs AI hypothesis explicit evidence/unknown.

## Acceptance and tests

Controlled programs each language with known scalars/branches/returns and detectable exceptions where supported; compare predictions to actual stepped execution, unknown unsafe paths, no state change, stale/frame/resume invalidation and AI disabled.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. The view is built once, natively, on the unified shell (after UI-008 and NF-018); the WebView workbench is not extended. **Place: the prediction section of the Debugger workspace and inline in the editor (U8, U14).** Observed, static and speculative results are visually distinct through tokens and never presented as certain.
