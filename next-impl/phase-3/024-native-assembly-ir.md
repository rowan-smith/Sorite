# 024 — Rust and C/C++ assembly, disassembly and IR

Priority: P1. Depends: 016, 017, 021.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 024 and global invariants. Skills: language-intelligence,security,integration-testing. Inspect starting points (not exhaustive): artifact subsystem; Rust/native providers; ide-debug source mapping; WebView.

## Implementation requirements

Shared native object/executable/library parser/disassembler where practical; generated assembly for functions/targets, architecture/offset/symbol/demangling/debug source mapping, optimisation/debug-release comparisons, LLVM IR and Rust MIR when toolchain supports. Integrate debugger current instruction view with 019. Explicit trusted compile; no executing inspected binaries, do not claim native source decompilation.

## Acceptance and tests

Real Rust/C/C++ debug/release artifacts, source mappings/symbols, assembly/IR comparisons, stripped/malformed/unsupported architecture gracefully, cancel and no execution.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. The view is built once, natively, on the unified shell (after UI-008 and NF-018); the WebView workbench is not extended. **Place: viewers open as read-only tabs in the editor workspace (U8).** Entry points are registered commands (context menu, Search Everywhere), contributed by the language module concerned; no ecosystem-specific control in the shared shell. Read-only and generated content is marked with the shared indicator; long-running generation reports progress through the notification service and can be cancelled.
