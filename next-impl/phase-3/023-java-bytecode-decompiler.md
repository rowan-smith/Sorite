# 023 — Java bytecode viewer and Java decompiler

Priority: P1. Depends: 014, 021.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 023 and global invariants. Skills: language-intelligence,security,integration-testing. Inspect starting points (not exhaustive): artifact subsystem; Java provider; WebView artifact tree/editor.

## Implementation requirements

Class/JAR packages/classes/methods/fields, constant pool, class metadata, JVM instructions/offsets/locals/exception tables/debug mappings, decompiled Java, dependency source navigation and source↔bytecode. Evaluate mature tools with licensing and version compatibility, no class loading/execution; bound archives.

## Acceptance and tests

Real compiled JAR with multiple classes/exception/debug data; inspect and decompile, dependency navigation, malformed class and oversized JAR, missing source mapping and cancellation.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.
