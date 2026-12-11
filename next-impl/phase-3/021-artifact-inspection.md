# 021 — Shared compiled artifact inspection and virtual documents

Priority: P1. Depends: 005, 012, 014, 015, 016, 017.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 021 and global invariants. Skills: architecture,security,fuzz-testing,performance. Inspect starting points (not exhaustive): ide-languages provider contracts; ide-core virtual docs/navigation; candidate ide-artifacts; WebView inspection panel/editor.

## Implementation requirements

Shared artifact identity, inspection/cancel, read-only virtual documents, metadata trees, symbols/instruction search, source mappings, comparison, bounded caches and rendering/capabilities. Treat binary/archive/metadata/debug info and tool output untrusted: bound input/decompression ratio/archive expansion/nesting/traversal/recursion/memory/output/jobs/time, prevent traversal, never execute/load inspected libraries or import modules. Supervise external tools; compiling or evaluating project requires trust and consent. Label inferred/decompiled source and missing mappings; native arbitrary machine-code decompilation excluded. Reuse shared navigation and AI context hooks.

## Acceptance and tests

Malformed binary/archive, zip traversal/bomb, oversized output/cancel, virtual document read-only and stale artifact invalidation, mapped/unmapped nav and provider failure; demonstrate provider vertical slice before expanding abstraction.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). This package introduces or extends a capability contract, so: the contract has a provider trait and a registry following ADR 0051; the first-party implementation registers through it; a synthetic second registrant is used in tests; views and status items are registered in the presentation registry; state changes are reported as invalidations (ADR 0052), never by a new fingerprint; commands are registered with handlers; every provider method declares an access class, and the caller's restrictions hold through nested calls (ADR 0053); writes go through the unified proposal (ADR 0058); new state lives in a subsystem that owns it (ADR 0054). Nothing contributed runs on the typing or rendering path. Load the platform-contracts skill. Depends on Phase 3A Stage C (PF-016 accepted).

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. The view is built once, natively, on the unified shell (after UI-008 and NF-018); the WebView workbench is not extended. **Place: viewers open as read-only tabs in the editor workspace (U8).** Entry points are registered commands (context menu, Search Everywhere), contributed by the language module concerned; no ecosystem-specific control in the shared shell. Read-only and generated content is marked with the shared indicator; long-running generation reports progress through the notification service and can be cancelled.
