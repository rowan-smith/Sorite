# UI-007 — Retrofit of delivered native views

**Task identifier:** UI-007. **Queue:** unified UI integration. **Priority:** P0.

## Objective

Bring every native view that was delivered before the unified shell onto it: the project tool window, the editor chrome, output, and whatever else the inventory lists as built earlier.

## Relevant architectural context

Unified UI U7, U8, U22 step 9. Delivered natively before this queue: the editor host (NF-003 to NF-006), the shell (NF-011), the explorer with file operations and local history (NF-012), the Output view, and the older egui panels (tasks_ui, debug_ui, prediction_ui, ai_ui, agent_ui) that later NF packages replace. Language modules already provide project structure (`JavaProjects`, `JsProjects`, `CppProjects`, the Rust and .NET providers); the full logical project model is P4-007.

## Dependencies and prerequisites

UI-005, UI-006. The inventory of UI-001 decides the exact list.

## Existing implementation to inspect or reuse

apps/desktop/src/explorer.rs, editor_host.rs, present.rs, shell_ui.rs and the *_ui.rs panels; `ide_workbench::model::{tabs, roots, output}`; the project providers of `ide-language-api`; core files, roots and history services.

## Functional requirements

- **Project tool window** (left, first entry). Header toolbar: focused project view, all files view, open files view, Follow Active File as a persistent toggle with a visible selected state, reveal active file, collapse all, more actions. No view drop-down, no footer controls.
- **Focused project view (interim):** logical projects, modules, packages, dependencies and sources from the project providers that exist; where no provider describes a root, the view says so and shows the files. All Files is the unfiltered tree. The choice persists per workspace. P4-007 to P4-009 replace the interim source with the logical project model without changing the view.
- **Open Files view (owner decision 2026-12-11):** the open documents, grouped by project where a provider knows the project and by root otherwise, with dirty and pinned indicators, close, and the same context menu as tabs; it reads the tab model and keeps no second list.
- File operations, multi-root, trust badges, version-control and ignore badges, context menus, local history and drag and drop keep working in both views; the tree uses the shared virtualised tree.
- **Editor chrome:** tab strip 36 high with dirty and pinned indicators, split groups, breadcrumb row, gutter (line numbers, breakpoints, change markers), scroll bars and the empty-editor state with the mark, all on tokens and shared components.
- **Output** and any other delivered bottom view become dock tabs with the shared tool-window header.
- Older egui panels not yet replaced are placed in the shell at their target location, restyled with tokens, and listed with the NF package that replaces them. A panel whose function is not complete is marked unavailable rather than shown as working.
- Remove native duplicate entry points the inventory found (menus or buttons that reach the same command by another path with other logic) once the unified entry is confirmed.

## Architectural and integration requirements

- The interim focused view reads provider data only through existing typed interfaces; it evaluates no build script and runs no tool without the execution permission.
- State and behaviour live in `ide-workbench` (toolkit-free, tested without a window); egui code in `apps/desktop` draws the model and forwards input (ADR 0044).
- The rules for every package in /docs/docs/roadmap/unified-ui.md#rules apply.
- Shared crates (`ide-core` and below) belong to the Phase 3 queue: write the request in the ledger, agree it with that owner, land it as agreed. Nothing here relaxes a guard test without the owner's approval.
- No new UI framework, rendering engine, plugin runtime or state-management dependency. A new dependency (font, icon set) needs the licence, maintenance and size review of docs/docs/development/dependencies.md and the owner's approval.

## Performance and resource requirements

- Tree virtualisation holds at a million entries; Follow Active File does not expand more than the path to the file.
- A hidden view builds and polls nothing; every list is virtualised; every history, queue and buffer has a stated bound.
- Record the U20 measures the package can affect against the UI-001 baseline, with the full conditions the native frontend specification lists. Numbers are advisory; never invented.

## Security and data-integrity requirements

- Workspace trust, per-root permissions and approvals stay enforced in the core. Trust, approval and extension-attribution chrome is never themeable, contributable or hidden by layout.
- No control invokes anything the command registry and the access classes (ADR 0053) would not allow.

## Platform compatibility requirements

- Linux x86_64 (X11 and Wayland), Windows x64, macOS arm64 and x64 build and test in CI. Evidence is labelled CI runner, virtual machine or physical machine; missing hardware adds a pending verification row and does not block.

## Exclusions and scope boundaries

- Views that an NF package is about to build (search, problems, terminal, debugger, version control, AI, settings) are built on the shell by that package, not here.
- The WebView workbench (`apps/desktop-web`) is not changed.
- No mock data, simulated state or placeholder success message; the prototype is a visual reference only.
- No merge to main, force-push, tag, release, signing or publication.

## Required automated and manual tests

- Model tests for the three project views, the toggle persistence and Follow Active File.
- Fixtures per ecosystem with a provider (Rust, .NET, Java, JavaScript, C++) show logical structure; a root without one shows the honest fallback.
- The existing explorer, history and editor tests still pass unchanged or are ported with a recorded reason.
- Scene snapshots in both themes; real-window check in the deep tier.

## Measurable acceptance criteria

- Every inventory line marked "delivered before the shell" is closed or carries the package that will close it.
- No functionality reachable before this package is unreachable after it.

## Required documentation and ADR updates

- Guides for the project tool window; limitations for the interim focused view.

## Known risks and limitations

- Provider data differs in depth per ecosystem: label what each view can and cannot know, never fill gaps with guesses.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the README in this directory, this file, /docs/docs/roadmap/unified-ui.md (the sections this package names) and ADR 0044. Load only the skills named here: rust-engineering, language-intelligence, accessibility-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality.
- Run the checks of the queue README for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for UI-007 to /docs/docs/roadmap/unified-ui-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with conditions, inventory lines closed, pending verification rows, limitations and unverified behaviour.
- Commit as `ui(007): …` and delete this file and its README line in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
