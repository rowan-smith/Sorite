# 025 — Python bytecode and generated JavaScript viewers

Priority: P1. Depends: 015, 017, 021.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 025 and global invariants. Skills: language-intelligence,security,integration-testing. Inspect starting points (not exhaustive): artifact subsystem; Python/JS providers; WebView.

## Implementation requirements

Python source function/module bytecode offsets/operands/constants/code-object/function metadata and source lines, version/implementation aware; use safe compilation/inspection of source or supported bytecode without importing/executing user module. JS/TS generated/transpiled output, source maps original↔generated, comparison and metadata; no requirement for engine-internal bytecode. Bound malformed source maps/bytecode, label inferred mapping.

## Acceptance and tests

Real selected Python version fixture with import sentinel never executed, code metadata/navigation, actual TS transpile/source map with navigation; malformed/oversized maps, unsupported Python version and cancellation.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. STOP for independent review after this package; do not continue without approval.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. The view is built once, natively, on the unified shell (after UI-008 and NF-018); the WebView workbench is not extended. **Place: viewers open as read-only tabs in the editor workspace (U8).** Entry points are registered commands (context menu, Search Everywhere), contributed by the language module concerned; no ecosystem-specific control in the shared shell. Read-only and generated content is marked with the shared indicator; long-running generation reports progress through the notification service and can be cancelled.
