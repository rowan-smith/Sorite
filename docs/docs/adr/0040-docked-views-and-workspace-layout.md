# 0040: Views are placed in three docks by a page-side model; the core stores the layout per workspace

- Status: Accepted by the owner on 2026-12-10 at the Phase 3 013E checkpoint.
- Date: 2026-12-09
- Builds on [0029](./0029-frontend-roles-after-phase-2-5h.md) and [0033](./0033-capability-and-command-contracts.md); Phase 3 task 011

:::note[Amendment (proposed, NF-011, 2026-12-11): the Rust model]
The native workbench ([ADR 0044](./0044-native-workbench-and-editor.md)) carries this decision in Rust: `ide_workbench::model` (`views`, `layouts`, `tabs`, `shell`, `palette`, `status`) holds the docks, groups and pickers, and the native application draws them ([shell](../architecture/native-frontend.md#shell)). Proposed changes to the decision, for the owner's review at checkpoint B:

1. **The registry is the core's.** Which views exist, and when they are offered, comes from the core's presentation registry (PF-010); the page's `dock.ts` and the Rust `views` table only place them. A view the registry does not offer is not drawn, but its placement is kept by id.
2. **Both workbenches share the stored layout.** The native shell reads and writes the same `workbench.toml` with the same view ids, so a layout carries over between the WebView and native workbenches.
3. **Sizes are the model's.** A dock's size lives in the layout; the toolkit's remembered size is copied back after a drag and dropped when the layout changes.
4. **Groups close documents only when no group shows them.** Closing a tab in one of several groups showing a document keeps the document open in the core.
5. **The consequence "egui keeps its single sidebar" no longer holds** for the native application, which has the three docks and rails.

Pinned tabs and the closed list stay per session in both workbenches.
:::

:::note[Amendment (proposed, UI-004, 2026-12-11): two activity bars and bar choices]
The unified shell ([unified UI](../roadmap/unified-ui.md) U4, U6, U7) changes how the native workbench presents the three docks. Proposed for the owner's review at the UI-008 checkpoint:

1. **Two activity bars.** The left bar has the left tool window's tools at the top and the bottom dock's at its foot: choosing a foot entry opens its tab in the bottom dock. The right bar has the right tool window's tools. Choosing the shown tool collapses its window; the three areas collapse and resize independently.
2. **Not every view is on a bar.** Each view has a default for being on its bar (Project, Search, Problems, Debug, Run, Terminal and the AI assistant are); the user puts views on or takes them off. The choice is stored in `WorkbenchLayout::bar` (id → on or off, bounded like `docks`, NF-R4), per workspace, and cleared by Reset Layout. A view a dock shows is on its bar while shown, so it can always be closed there. Views stay reachable through the View menu, the palette and one command each.
3. **Native defaults.** A layout nobody has changed (the core's default) starts with the reference sizes (left 260, right 305, dock 230) and the dock on Problems. Debug and Run (`tasks`) default to the bottom dock in the native workbench; the WebView keeps its defaults. A moved view is stored as before, so a layout still carries over.
4. **Small windows.** Tool windows give way before the editor (right first, then left, then the dock); the stored sizes are kept for a larger window.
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
