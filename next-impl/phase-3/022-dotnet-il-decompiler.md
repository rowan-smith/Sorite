# 022 — .NET IL viewer and C# decompiler

Priority: P1. Depends: 017, 021.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 022 and global invariants. Skills: language-intelligence,security,integration-testing. Inspect starting points (not exhaustive): artifact subsystem; .NET provider; WebView artifact tree and virtual editor.

## Implementation requirements

Managed assembly/references metadata tree namespaces/types/methods/fields/properties; CIL opcodes/operands/offsets/tokens/signatures/locals/exception regions; PDB/source maps, navigation source↔IL, decompiled C#, go-to-definition into compiled dependencies and search/nav in decompiled docs. Evaluate existing metadata/decompiler tools, license/redistribution, don't load assemblies or implement full decompiler.

## Acceptance and tests

Compile representative managed fixture with methods/exception/metadata/PDB, inspect actual IL and decompile dependency with navigation, no execution, malformed assembly and cancellation, missing symbol/tool messages.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.
