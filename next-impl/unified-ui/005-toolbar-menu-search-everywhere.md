# UI-005 — Top toolbar, application menu and Search Everywhere

**Task identifier:** UI-005. **Queue:** unified UI integration. **Priority:** P0.

## Objective

The global toolbar of the reference over the existing commands: mark, application menu, project selector, branch selector, Search Everywhere, run controls and settings.

## Relevant architectural context

Unified UI U5, U15 (interim). The palette, quick open and workspace-symbol search exist as models (`palette`, PF-007 commands); tasks and debug launch exist in the core; persistent run and debug profiles arrive with Phase 3 018; the version-control service is provider-neutral with Git as its first provider.

## Dependencies and prerequisites

UI-004.

## Existing implementation to inspect or reuse

crates/ide-workbench/src/model/{palette,commands,menus,roots}.rs; apps/desktop/src/shell_ui.rs, tasks_ui.rs, debug_ui.rs; core `vcs`, `tasks`, `debug`, `symbols`, search services; the first-party dialogs of the native application.

## Functional requirements

- Toolbar, 44 high, left to right: Sorite mark, application menu, project or workspace selector, branch selector, Search Everywhere field, run configuration selector, Run, Debug, Settings. Stop and Restart appear while something runs. Items collapse by priority in a narrow window.
- **Application menu** from registered commands: new file or project, open project or workspace, recent projects, close project, save, save all, restart, exit. An entry appears only when its command exists: Power Save Mode and invalidate caches have no backing subsystem yet and arrive with P4-004 and P4-003. On macOS the native menu bar remains the platform convention and lists the same commands.
- **Project selector:** the workspace and its roots, recent workspaces, open and close; reuses the multi-root model.
- **Branch selector:** current branch of the active repository with switch, create and fetch where the provider supports them; reads the same repository state as the version-control tool window, one model, no second cache. Hidden when no repository.
- **Search Everywhere:** one surface merging the existing palette, quick open and symbol search into categories: files, recent files, symbols (classes, types, methods as the provider reports them), actions, settings, and a hand-over to workspace search. Incremental and cancellable; a category with no provider is absent; approximate results are labelled.
- **Run controls (interim):** the selector lists the run and debug targets the core can already launch (tasks, debug launches from language modules); Run and Debug start the selected one; Stop and Restart act on the active session. The configuration editor of U15 belongs to Phase 3 018, which replaces this interim wiring; until then "Edit configurations" opens the existing task editor.
- Settings opens the existing settings surface until NF-023 delivers the dialog of U16.
- Every toolbar item is a registered command with a tooltip, shortcut and accessible name.

## Architectural and integration requirements

- No language-specific field or label in the toolbar; run targets and their names come from language modules.
- Requests to the core owner, if needed: recent-projects listing, a restart command. Record them in the ledger.
- State and behaviour live in `ide-workbench` (toolkit-free, tested without a window); egui code in `apps/desktop` draws the model and forwards input (ADR 0044).
- The rules for every package in /docs/docs/roadmap/unified-ui.md#rules apply.
- Shared crates (`ide-core` and below) belong to the Phase 3 queue: write the request in the ledger, agree it with that owner, land it as agreed. Nothing here relaxes a guard test without the owner's approval.
- No new UI framework, rendering engine, plugin runtime or state-management dependency. A new dependency (font, icon set) needs the licence, maintenance and size review of docs/docs/development/dependencies.md and the owner's approval.

## Performance and resource requirements

- Search Everywhere queries are debounced, cancelled on the next keystroke and bounded per category; the toolbar does no work while idle.
- A hidden view builds and polls nothing; every list is virtualised; every history, queue and buffer has a stated bound.
- Record the U20 measures the package can affect against the UI-001 baseline, with the full conditions the native frontend specification lists. Numbers are advisory; never invented.

## Security and data-integrity requirements

- Switching branch, closing a project and restart go through the existing confirmation and unsaved-changes rules.
- Workspace trust, per-root permissions and approvals stay enforced in the core. Trust, approval and extension-attribution chrome is never themeable, contributable or hidden by layout.
- No control invokes anything the command registry and the access classes (ADR 0053) would not allow.

## Platform compatibility requirements

- Linux x86_64 (X11 and Wayland), Windows x64, macOS arm64 and x64 build and test in CI. Evidence is labelled CI runner, virtual machine or physical machine; missing hardware adds a pending verification row and does not block.

## Exclusions and scope boundaries

- The run and debug configuration editor (Phase 3 018); Power Save Mode and cache invalidation (Phase 4).
- The WebView workbench (`apps/desktop-web`) is not changed.
- No mock data, simulated state or placeholder success message; the prototype is a visual reference only.
- No merge to main, force-push, tag, release, signing or publication.

## Required automated and manual tests

- Model tests for each selector and for Search Everywhere ranking, cancellation and category absence.
- kittest: keyboard-only use of every toolbar item; narrow-window overflow; branch selector and tool window show the same state after a branch change made outside Sorite.
- Run, Debug, Stop and Restart against the fake debug adapter and a real task.
- Scene snapshots in both themes.

## Measurable acceptance criteria

- Every toolbar item invokes a registered command; no entry without backing.
- The palette, quick open and symbol search remain reachable by their existing shortcuts and are no longer separate duplicate surfaces.

## Required documentation and ADR updates

- Guides for the toolbar and Search Everywhere; guides/keyboard.md regenerated; limitations for the interim run selector.

## Known risks and limitations

- Merging three search surfaces can regress their speed: measure against the baseline.
- The native macOS menu bar needs the `muda` dependency, still unapproved.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the README in this directory, this file, /docs/docs/roadmap/unified-ui.md (the sections this package names) and ADR 0044. Load only the skills named here: rust-engineering, accessibility-testing, integration-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality.
- Run the checks of the queue README for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for UI-005 to /docs/docs/roadmap/unified-ui-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with conditions, inventory lines closed, pending verification rows, limitations and unverified behaviour.
- Commit as `ui(005): …` and delete this file and its README line in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
