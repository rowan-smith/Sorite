# 022 — .NET IL viewer and C# decompiler

Priority: P1. Depends: 017, 021.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 022 and global invariants. Skills: language-intelligence,security,integration-testing. Inspect starting points (not exhaustive): artifact subsystem; .NET provider; WebView artifact tree and virtual editor.

## Implementation requirements

Managed assembly/references metadata tree namespaces/types/methods/fields/properties; CIL opcodes/operands/offsets/tokens/signatures/locals/exception regions; PDB/source maps, navigation source↔IL, decompiled C#, go-to-definition into compiled dependencies and search/nav in decompiled docs. Evaluate existing metadata/decompiler tools, license/redistribution, don't load assemblies or implement full decompiler.

## Acceptance and tests

Compile representative managed fixture with methods/exception/metadata/PDB, inspect actual IL and decompile dependency with navigation, no execution, malformed assembly and cancellation, missing symbol/tool messages.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. The view is built once, natively, on the unified shell (after UI-008 and NF-018); the WebView workbench is not extended. **Place: viewers open as read-only tabs in the editor workspace (U8).** Entry points are registered commands (context menu, Search Everywhere), contributed by the language module concerned; no ecosystem-specific control in the shared shell. Read-only and generated content is marked with the shared indicator; long-running generation reports progress through the notification service and can be cancelled.
