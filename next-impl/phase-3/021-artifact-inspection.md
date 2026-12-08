# 021 — Shared compiled artifact inspection and virtual documents

Priority: P1. Depends: 005, 012, 014, 015, 016, 017.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 021 and global invariants. Skills: architecture,security,fuzz-testing,performance. Inspect starting points (not exhaustive): ide-languages provider contracts; ide-core virtual docs/navigation; candidate ide-artifacts; WebView inspection panel/editor.

## Implementation requirements

Shared artifact identity, inspection/cancel, read-only virtual documents, metadata trees, symbols/instruction search, source mappings, comparison, bounded caches and rendering/capabilities. Treat binary/archive/metadata/debug info and tool output untrusted: bound input/decompression ratio/archive expansion/nesting/traversal/recursion/memory/output/jobs/time, prevent traversal, never execute/load inspected libraries or import modules. Supervise external tools; compiling or evaluating project requires trust and consent. Label inferred/decompiled source and missing mappings; native arbitrary machine-code decompilation excluded. Reuse shared navigation and AI context hooks.

## Acceptance and tests

Malformed binary/archive, zip traversal/bomb, oversized output/cancel, virtual document read-only and stale artifact invalidation, mapped/unmapped nav and provider failure; demonstrate provider vertical slice before expanding abstraction.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.
