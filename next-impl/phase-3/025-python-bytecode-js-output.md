# 025 — Python bytecode and generated JavaScript viewers

Priority: P1. Depends: 015, 017, 021.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 025 and global invariants. Skills: language-intelligence,security,integration-testing. Inspect starting points (not exhaustive): artifact subsystem; Python/JS providers; WebView.

## Implementation requirements

Python source function/module bytecode offsets/operands/constants/code-object/function metadata and source lines, version/implementation aware; use safe compilation/inspection of source or supported bytecode without importing/executing user module. JS/TS generated/transpiled output, source maps original↔generated, comparison and metadata; no requirement for engine-internal bytecode. Bound malformed source maps/bytecode, label inferred mapping.

## Acceptance and tests

Real selected Python version fixture with import sentinel never executed, code metadata/navigation, actual TS transpile/source map with navigation; malformed/oversized maps, unsupported Python version and cancellation.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. STOP for independent review after this package; do not continue without approval.
