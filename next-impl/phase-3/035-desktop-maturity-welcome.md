# 035 — Welcome, recent projects, context menus and desktop maturity

Priority: P1/P2. Depends: 011, 013, 018, 019, 026, 028, 030, 034.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 035 and global invariants. Skills: accessibility-testing,visual-testing,security,performance. Inspect starting points (not exhaustive): apps/desktop-web workbench and session-host; ide-core config/commands; existing PTY.

## Implementation requirements

Welcome/no-workspace screen independent of services: new project via registered templates, open project/folder/saved workspace, clone, add root, new window where supported, settings/toolchains, return from workspace; authorised scaffold/clone/restore. Recent project local canonical ID/name/path or saved ID/languages/time/pin/label/availability, dedup aliases/case, order/search/pin/remove/clear/reopen/new window/copy/reveal/relocate missing paths; removing history never deletes data, no auto scan/index/execute/share. Startup always welcome/reopen last/restore sessions/explicit CLI wins; never restore running tasks/debug/PTY/agents. Branded splash in 038.
Context menus via command registry: editor cut/copy/paste/select/undo/redo/find/definition/implementation/references/docs/refactor/format/imports/fixes/run/debug tests/breakpoint/blame/diff/history/artifact/AI; explorer new file/folder/project item/open split/rename/move/copy/duplicate/delete/path/reveal/terminal/search/build/run/debug/test/Git/submodule/deps/ignore; tabs close variants/unchanged/all/pin/reopen/move group/split/path/reveal/history/compare; recent projects, Git branches/commits/blame, tests/deps/debug vars/breakpoints/terminal/artifact/profiler/problems/rails. Selection/capability/state/ownership/permission availability, grouped submenus/shortcuts/keyboard access, recheck invocation, unsaved protection.
Visual searchable settings global/workspace/project/language, keymaps/shortcut editor, profile activation, import/export without secrets, schema associations/cache, EditorConfig precedence and ignore visibility. Persist nonsecret history/startup/last workspace/selected config/window placement/rails/panel sizes/tabs/layout, atomic validated migration and multi-window conflict protection/reset. Terminal ANSI styles, mouse selection/copy, safe hyperlinks, tabs/splits/search bounded scrollback/prefs and process cleanup. Full IME composition, screen reader text/caret/selection, keyboard focus/high contrast/color-independent indicators, grapheme/bidi/shaping/ligatures as supported, DPI. Optional minimap/custom toolbar, no hidden panel work. Status bar clickable branch/trust/lang/line-col/indent/encoding/EOL/activity/AI.

## Acceptance and tests

Restart and recent missing/moved/pinned/dedup/clear workflows, no services on welcome, create/clone authorization, saved multi-root, settings migration and two-window write conflict, context action equivalence with palette/toolbar/keys and dirty tabs, rail layout restore/active session hidden, ANSI/selection/link, native DPI/IME/screen reader evidence; no duplicate egui UI.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. STOP for independent review after this package; do not continue without approval.

## Amendment 2026-12-09

The settings and toolchains entry points open the Development Environment view delivered by 013D; do not build a second toolchain surface. The comprehensive Architect redesign of these screens (toolbar, rails, explorer modes, settings hub) is Phase 5; deliver function here with the existing presentation and avoid visual work that Phase 5 will replace.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). This package introduces or extends a capability contract, so: the contract has a provider trait and a registry following ADR 0051; the first-party implementation registers through it; a synthetic second registrant is used in tests; views and status items are registered in the presentation registry; state changes are reported as invalidations (ADR 0052), never by a new fingerprint; commands are registered with handlers; every provider method declares an access class, and the caller's restrictions hold through nested calls (ADR 0053); writes go through the unified proposal (ADR 0058); new state lives in a subsystem that owns it (ADR 0054). Nothing contributed runs on the typing or rendering path. Load the platform-contracts skill. Depends on Phase 3A Stage C (PF-016 accepted).

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. The view is built once, natively, on the unified shell (after UI-008 and NF-018); the WebView workbench is not extended. **Place: welcome as the empty-workspace state of the editor workspace with the mark and "Intelligence by design"; recent projects in the application menu and the project selector (U5); context menus through the shared context-menu component (U19).** This package delivers function on the unified shell; it adds no separate welcome window chrome.
