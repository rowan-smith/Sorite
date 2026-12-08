# 024 — Rust and C/C++ assembly, disassembly and IR

Priority: P1. Depends: 016, 017, 021.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 024 and global invariants. Skills: language-intelligence,security,integration-testing. Inspect starting points (not exhaustive): artifact subsystem; Rust/native providers; ide-debug source mapping; WebView.

## Implementation requirements

Shared native object/executable/library parser/disassembler where practical; generated assembly for functions/targets, architecture/offset/symbol/demangling/debug source mapping, optimisation/debug-release comparisons, LLVM IR and Rust MIR when toolchain supports. Integrate debugger current instruction view with 019. Explicit trusted compile; no executing inspected binaries, do not claim native source decompilation.

## Acceptance and tests

Real Rust/C/C++ debug/release artifacts, source mappings/symbols, assembly/IR comparisons, stripped/malformed/unsupported architecture gracefully, cancel and no execution.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.
