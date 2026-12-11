# 023 — Java bytecode viewer and Java decompiler

Priority: P1. Depends: 014, 021.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 023 and global invariants. Skills: language-intelligence,security,integration-testing. Inspect starting points (not exhaustive): artifact subsystem; Java provider; WebView artifact tree/editor.

## Implementation requirements

Class/JAR packages/classes/methods/fields, constant pool, class metadata, JVM instructions/offsets/locals/exception tables/debug mappings, decompiled Java, dependency source navigation and source↔bytecode. Evaluate mature tools with licensing and version compatibility, no class loading/execution; bound archives.

## Acceptance and tests

Real compiled JAR with multiple classes/exception/debug data; inspect and decompile, dependency navigation, malformed class and oversized JAR, missing source mapping and cancellation.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. The view is built once, natively, on the unified shell (after UI-008 and NF-018); the WebView workbench is not extended. **Place: viewers open as read-only tabs in the editor workspace (U8).** Entry points are registered commands (context menu, Search Everywhere), contributed by the language module concerned; no ecosystem-specific control in the shared shell. Read-only and generated content is marked with the shared indicator; long-running generation reports progress through the notification service and can be cancelled.
