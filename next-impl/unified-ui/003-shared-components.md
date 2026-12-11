# UI-003 — Shared native components and interaction rules

**Task identifier:** UI-003. **Queue:** unified UI integration. **Priority:** P0.

## Objective

The reusable components every view is built from, each with its keyboard and accessibility behaviour, so that later packages assemble views instead of drawing them.

## Relevant architectural context

Unified UI U19, U21. apps/desktop/src/ui_kit.rs holds the current helpers; NF-005 and NF-006 give the accessibility and input foundations; user text is shaped by the editor view's layout (labels.rs).

## Dependencies and prerequisites

UI-002.

## Existing implementation to inspect or reuse

apps/desktop/src/ui_kit.rs, labels.rs, shell_ui.rs; `ide_workbench::model::{focus, menus, geometry}`; the kittest UI tests and a11y_tree_check.py.

## Functional requirements

- Components, model in `ide-workbench` and drawing in `apps/desktop`: tool-window frame with header and compact toolbar; activity-bar button with selected state and badge; icon button and toggle; toolbar and separators; editor tab strip (36 high, dirty indicator, close, overflow); virtualised tree and list with lazy children; table and result grid (virtualised rows and columns, bounded); search input with option toggles; context menu and drop-down menu; modal dialog with header, body, footer; settings controls (toggle, select, number, text, path, list, key binding); notification item; progress (determinate, indeterminate, cancellable); splitters resizable by pointer and keyboard.
- State components used by every view: loading, empty, error with a way forward, and **unavailable** with the reason (U2).
- Interaction rules in one place: focus order and visible focus ring; tooltips with the shortcut on icon-only controls; Escape closes transient surfaces; modal focus is trapped and restored; menu key and Shift+F10 open context menus; consistent hover, pressed, selected and disabled states.
- Small-window behaviour: toolbars collapse items into an overflow menu by priority; nothing overlaps.
- A component gallery example (developer build only) that shows every component in both themes, used by the snapshots.

## Architectural and integration requirements

- Components hold no service logic and no state the model does not own.
- Any text that can contain user content is shaped by the editor view's layout.
- State and behaviour live in `ide-workbench` (toolkit-free, tested without a window); egui code in `apps/desktop` draws the model and forwards input (ADR 0044).
- The rules for every package in /docs/docs/roadmap/unified-ui.md#rules apply.
- Shared crates (`ide-core` and below) belong to the Phase 3 queue: write the request in the ledger, agree it with that owner, land it as agreed. Nothing here relaxes a guard test without the owner's approval.
- No new UI framework, rendering engine, plugin runtime or state-management dependency. A new dependency (font, icon set) needs the licence, maintenance and size review of docs/docs/development/dependencies.md and the owner's approval.

## Performance and resource requirements

- Tree, list and grid cost is proportional to the visible rows; assert with the model's counters at a million entries.
- A hidden view builds and polls nothing; every list is virtualised; every history, queue and buffer has a stated bound.
- Record the U20 measures the package can affect against the UI-001 baseline, with the full conditions the native frontend specification lists. Numbers are advisory; never invented.

## Security and data-integrity requirements

- Workspace trust, per-root permissions and approvals stay enforced in the core. Trust, approval and extension-attribution chrome is never themeable, contributable or hidden by layout.
- No control invokes anything the command registry and the access classes (ADR 0053) would not allow.

## Platform compatibility requirements

- Linux x86_64 (X11 and Wayland), Windows x64, macOS arm64 and x64 build and test in CI. Evidence is labelled CI runner, virtual machine or physical machine; missing hardware adds a pending verification row and does not block.

## Exclusions and scope boundaries

- No general-purpose widget set: only components the inventory needs.
- The WebView workbench (`apps/desktop-web`) is not changed.
- No mock data, simulated state or placeholder success message; the prototype is a visual reference only.
- No merge to main, force-push, tag, release, signing or publication.

## Required automated and manual tests

- kittest tests per component: keyboard-only operation, role and name in the accessibility tree, focus trap and restore for dialogs.
- Scene snapshots of the gallery in both themes and at 100 and 200 per cent.
- The accessibility tree check on Linux, Windows and macOS runners.

## Measurable acceptance criteria

- Every component the placement table needs exists, is keyboard operable and is named in the accessibility tree.
- The NF-011 open gaps for splitter keyboard resize and menu-key context menus are closed.

## Required documentation and ADR updates

- architecture/native-frontend.md: the component list and the interaction rules; guides/keyboard.md regenerated.

## Known risks and limitations

- Scope creep into a toolkit: stop and ask the owner if a component seems to need a layout engine or styling system of its own.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the README in this directory, this file, /docs/docs/roadmap/unified-ui.md (the sections this package names) and ADR 0044. Load only the skills named here: rust-engineering, accessibility-testing, visual-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality.
- Run the checks of the queue README for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for UI-003 to /docs/docs/roadmap/unified-ui-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with conditions, inventory lines closed, pending verification rows, limitations and unverified behaviour.
- Commit as `ui(003): …` and delete this file and its README line in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
