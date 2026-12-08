# 011 — Desktop shell, shared commands, editor groups and docking

Priority: P0/P1. Depends: 002, 004, 005.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 011 and global invariants. Skills: architecture,accessibility-testing,visual-testing,performance. Inspect starting points (not exhaustive): apps/desktop-web/src/workbench/App.tsx, ContextMenu.tsx, Splitter.tsx; editor/split.ts, sync.ts, registry.ts; session-host.

## Implementation requirements

Extend existing WebView multi-cursor and split features (verify first, no duplicate). Multiple carets/selections, Rust-owned undo/redo, canonical document across views, line duplicate/move/delete, split groups, draggable/pinned tabs and reopen closed. Shell with central editor, top execution toolbar foundation, independent left/right collapsible icon rails and bottom panel; dock/relocate/reorder/pin/hide, resizable widths, toggle active panel, shortcuts, tooltip/accessible labels, focus restore, distraction-free/reset, persistent global/workspace layout. Default left project/search/Git/history/structure/tests/deps; right AI/docs/resources/artifacts/profiling/notifications; bottom terminal/run/debug/problems/test/build/profile. Register panels lazily; no hidden rendering or unnecessary background work, hiding active session doesn't kill it. Shared commands rather than local action logic. Retain egui fallback without new feature parity.

## Acceptance and tests

WebView interaction tests for multi-caret undo, split sync and stale replies, tab move/dirty close, independently collapsed rails, relocated panels, layout restore and keyboard focus; ensure hidden panel no rendering/subscriptions when not needed and active execution survives hiding.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.
