# 0040: Views are placed in three docks by a page-side model; the core stores the layout per workspace

- Status: Accepted by the owner on 2026-12-10 at the Phase 3 013E checkpoint.
- Date: 2026-12-09
- Builds on [0029](./0029-frontend-roles-after-phase-2-5h.md) and [0033](./0033-capability-and-command-contracts.md); Phase 3 task 011

:::note[Rust successor of the page-side model]
The native workbench ([ADR 0044](./0044-native-workbench-and-editor.md)) has a Rust port of this model with the same rules and stored layout: `ide_workbench::model::views` and `layouts` (NF-007, [workbench model](../architecture/native-frontend.md#workbench-model)). This ADR is amended when the native shell uses it (NF-011).
:::

## Context

Task 011 asks for a desktop shell with independent left and right icon rails and a bottom panel, views that can be moved, reordered, hidden and pinned, distraction-free mode, a layout reset, and a layout that persists globally and per workspace. Views must render only when shown, and hiding one must not stop work it started. ADR 0029 makes the WebView the primary frontend and keeps egui as a fallback without new features.

## Decision

- **Three docks, one registry.** `src/workbench/dock.ts` lists every view with its default dock and offers pure functions (show, toggle, move, reorder, hide, reset, distraction-free). The page renders the view each dock shows; there is no docking library (dockview, golden-layout): the need is three fixed docks, not free-floating windows.
- **The core stores the layout.** `WorkbenchLayout` gains the right side bar, the bottom panel's view, moved views (`docks`: id → dock), order, and distraction-free. `WorkbenchState::set_layout` keeps it as the global layout and as the open workspace's own (10 most recent); `workbench_info` returns the workspace's own layout, else the global one. Everything is clamped: unknown docks are dropped, ids are bounded and checked, duplicates removed.
- **Views are lazy.** Only a shown view mounts; work that outlives a view (tasks, terminals, debugging) is owned by Rust, so hiding a view only stops drawing it.
- **Shell actions are commands.** Layout, tab and line actions are registry commands (palette, keys and toolbar run the same code); the run toolbar calls existing task and debug commands.

## Consequences

- An extension or later task adds a view by adding it to the registry; the user's placement for it is kept by id even while it is absent.
- Pinned tabs and the reopen list are per session (the documents themselves are reopened from disk through the core).
- egui keeps its single sidebar.

## Alternatives considered

- **A docking library.** Adds a dependency and its own state model for features (floating, tabbed groups in any dock) the spec does not ask for.
- **Layout in browser storage.** Would bypass the core's bounded, per-workspace state and the WebView's storage policy.

## Validation

`tests/dock.test.ts`, `tests/tabsModel.test.ts`, `src-tauri/tests/workbench.rs` (`layout_and_recent_folders_persist_and_recent_reopens_by_index`), and a real-app run under Xvfb. See the [validation ledger](../roadmap/phase-3-validation.md#011--desktop-shell-shared-commands-editor-groups-and-docking).
