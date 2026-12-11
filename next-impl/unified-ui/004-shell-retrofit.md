# UI-004 — Shell retrofit: activity bars, tool windows, dock, status bar, persistence

**Task identifier:** UI-004. **Queue:** unified UI integration. **Priority:** P0.

## Objective

Bring the delivered native shell (NF-011) to the unified shell: two activity bars, independent left and right tool windows, the bottom dock, a minimal status bar, and layout that persists.

## Relevant architectural context

Unified UI U4, U6, U11, U17. NF-011 delivered rails, three docks, tabs, splits, status bar, palette, quick open and menus over `ide_workbench::model::{shell, views, layouts, status}`; layouts are stored in the core's workbench.toml (ADR 0040), shared with the WebView workbench.

## Dependencies and prerequisites

UI-003.

## Existing implementation to inspect or reuse

crates/ide-workbench/src/model/{shell,views,layouts,status,geometry}.rs; apps/desktop/src/shell_ui.rs, shell_tests.rs, snapshots/shell-*.scene; ADR 0040; the presentation registry (PF-010) which replaces the static `VIEWS` table.

## Functional requirements

- Default layout and sizes of U4. Left activity bar: Project, Search, Git at the top; Problems, Debug, Run, Terminal at the bottom, each bottom entry opening its dock tab. Right activity bar: Notifications, then registered contextual tools.
- An entry is on a bar only when its view exists and has something to show (capability present); entries for views not yet built natively are absent, not disabled placeholders.
- Selecting the active entry collapses its tool window; selecting another switches. Left tool window, right tool window and dock collapse and resize independently; with all collapsed the editor fills the window.
- Views register through the presentation registry with a default place, default visibility and a user-configurable visibility (show, hide, move, reorder, reset), so new tools do not clutter the bars. Moving views between docks (ADR 0040) keeps working.
- Persistence per workspace: sizes, visibility, selected view per tool window, dock tab, bar configuration; restored at start; a corrupt layout falls back to the default with a notice.
- Showing, hiding, resizing or switching never recreates an editor view and never ends a session, process or task: assert by counters.
- Status bar, single row, 24 high: workspace trust, indexing or analysis state only when a subsystem reports it, cursor position, encoding, line endings, language mode, contextual progress. The version-control branch moves to the toolbar (UI-005). No invented readiness text.
- Configurable shortcuts for every tool window and for focus movement between bars, tool windows, editor and dock.
- Small windows: tool windows give way before the editor; minimum sizes; bars stay reachable.

## Architectural and integration requirements

- The layout file stays compatible with the WebView workbench while it exists: additions are versioned and ignored by the older reader.
- State and behaviour live in `ide-workbench` (toolkit-free, tested without a window); egui code in `apps/desktop` draws the model and forwards input (ADR 0044).
- The rules for every package in /docs/docs/roadmap/unified-ui.md#rules apply.
- Shared crates (`ide-core` and below) belong to the Phase 3 queue: write the request in the ledger, agree it with that owner, land it as agreed. Nothing here relaxes a guard test without the owner's approval.
- No new UI framework, rendering engine, plugin runtime or state-management dependency. A new dependency (font, icon set) needs the licence, maintenance and size review of docs/docs/development/dependencies.md and the owner's approval.

## Performance and resource requirements

- Panel switching and collapse are measured against the baseline; a collapsed tool window releases its view resources after the model's stated delay without disturbing running work.
- A hidden view builds and polls nothing; every list is virtualised; every history, queue and buffer has a stated bound.
- Record the U20 measures the package can affect against the UI-001 baseline, with the full conditions the native frontend specification lists. Numbers are advisory; never invented.

## Security and data-integrity requirements

- Workspace trust, per-root permissions and approvals stay enforced in the core. Trust, approval and extension-attribution chrome is never themeable, contributable or hidden by layout.
- No control invokes anything the command registry and the access classes (ADR 0053) would not allow.

## Platform compatibility requirements

- Linux x86_64 (X11 and Wayland), Windows x64, macOS arm64 and x64 build and test in CI. Evidence is labelled CI runner, virtual machine or physical machine; missing hardware adds a pending verification row and does not block.

## Exclusions and scope boundaries

- The toolbar content (UI-005) and the notification view (UI-006).
- The WebView workbench (`apps/desktop-web`) is not changed.
- No mock data, simulated state or placeholder success message; the prototype is a visual reference only.
- No merge to main, force-push, tag, release, signing or publication.

## Required automated and manual tests

- Model tests: toggle, switch, collapse, resize, persistence round trip, corrupt layout, reset, registration and visibility.
- kittest: keyboard-only walk of bars, tool windows and dock; editor state preserved across every toggle (caret, selection, scroll, undo, focus).
- Scene snapshots of the default layout, everything collapsed, and a small window, in both themes.
- Real-window check on three systems in the deep tier.

## Measurable acceptance criteria

- The default layout matches the reference sizes and groups; the inventory lines for the shell are closed.
- No editor view is rebuilt by any shell operation (counter evidence).

## Required documentation and ADR updates

- architecture/native-frontend.md shell section; ADR 0040 amendment (proposed) for the two activity bars and registration; guides for layout.

## Known risks and limitations

- The shared layout file: a format change must not break the WebView workbench that is still the default.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the README in this directory, this file, /docs/docs/roadmap/unified-ui.md (the sections this package names) and ADR 0044. Load only the skills named here: rust-engineering, accessibility-testing, visual-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality.
- Run the checks of the queue README for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for UI-004 to /docs/docs/roadmap/unified-ui-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with conditions, inventory lines closed, pending verification rows, limitations and unverified behaviour.
- Commit as `ui(004): …` and delete this file and its README line in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
