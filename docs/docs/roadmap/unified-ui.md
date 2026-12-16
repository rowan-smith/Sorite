---
title: Unified UI integration
---

# Sorite — Unified IDE UI integration

Status: **plan adopted by the owner on 2026-12-11, with UI-008 as a separate checkpoint; implementation not started.** Requested by the owner on 2026-12-11. This page changes work packages and their order; the owner's decisions of the same day are recorded at the end.

The owner asked for three things:

1. Build the unified interface **as we go**: every remaining package that adds a view builds it on the shared shell, tokens and components.
2. **Retroactively** bring what already exists onto the same shell.
3. Keep a **polish pass at the end** for anything not addressed earlier.

This is a consolidation of the user interface. It is not a rewrite of the editor, the core or the frontend architecture.

## The design reference

| Reference | Where | Use |
|---|---|---|
| The owner's specification (24 sections) | Condensed below as requirements U3 to U24, same numbering as the owner's text | Authoritative for behaviour |
| Interactive HTML prototype | [`sorite-ui-prototype.html`](pathname:///design/sorite-ui-prototype.html) (`docs/static/design/`) | Visual and interaction reference only |
| Whiteboard sketches | Not in the repository | Not needed: the owner decided on 2026-12-11 that the HTML prototype is the reference |

:::warning[The prototype is not source code and not a data source]

The prototype simulates everything: sample files, a fake Git state, fake databases, a "Process running (simulated)" console and toast messages that say "preview action only". None of that is copied. A control exists in Sorite only when a real service stands behind it; where a feature is incomplete, the interface says so (U2).

:::

This reference **replaces the Architect V3 values** that Phase 5 was planned on (colours, sizes, rail contents, settings grouping). The Architect direction and this one agree in substance; where they differ, this page wins. The differences are listed under [Reconciliation](#reconciliation-with-earlier-decisions).

## Where it is built

"Prefer the existing frontend and rendering architecture" (U19) means the **native workbench** of [ADR 0044](../adr/0044-native-workbench-and-editor.md): `ide-workbench` (toolkit-free model), `ide-editor-view`, and the egui application in `apps/desktop`, over the shared Rust core. The WebView workbench is frozen for parity since Phase 3 013E and receives fixes only, so the unified interface is built once, natively. The WebView workbench keeps its current appearance. Since checkpoint C (2026-12-15) it is kept and maintained beside the native workbench, as a possible base for future browser work ([amendment](./native-frontend-migration.md#amendment-2026-12-15-both-frontends-are-kept)); it is not removed.

```mermaid
flowchart LR
  F[UI-001 to UI-008<br/>audit, tokens, components,<br/>shell, toolbar, notifications,<br/>retrofit, checkpoint] --> G[Every later view package<br/>NF-013 on, Phase 3 018 on,<br/>Phase 4: built on the shell]
  G --> P[Phase 5<br/>polish and verification of<br/>whatever is left]
  P --> R[Implementation report<br/>P5-020 and FINAL-001]
```

## Requirements

Numbering follows the owner's specification. Each line is a requirement; the package table further down says where it is delivered.

### U2 Principles

- Review the repository, architecture, existing UI, phase specifications and delivered functionality before changing the application.
- Inventory every implemented feature and its current entry point; map it into the new interface; list incomplete features, disconnected controls and duplicate implementations.
- Preserve existing functionality, architectural boundaries and performance work.
- No mock functionality, fabricated data, placeholder success messages or unnecessary rewrites. Incomplete functionality is shown as unavailable, never as working.

### U3 Visual identity

- Product name Sorite; the blue accumulation mark; the line "Intelligence by design".
- Dark graphite by default, blue accent; compact, professional, understated. Consistent icons, typography, spacing and interaction states. Light and dark through shared tokens.
- Avoid heavy rounding, gradients, shadows, whitespace, oversized controls and a web-dashboard look. Prioritise density, legibility and editor space.

Starting tokens (dark), to be refined for accessibility and consistency:

| Role | Value | Role | Value |
|---|---|---|---|
| Editor background | `#171A20` | Accent | `#699BFF` |
| Panel background | `#1C2027` | Selection | `#273953` |
| Toolbar background | `#20242C` | Success | `#79C9A2` |
| Borders | `#30353F` | Warning | `#E6B96F` |
| Primary text | `#C9CFD9` | Error | `#EE8591` |
| Secondary text | `#858E9E` | | |

### U4 Application shell

- One shell: global top toolbar, left activity bar, left tool window, central editor workspace, right tool window, right activity bar, bottom execution and diagnostics dock, minimal status bar, and shared modal, context-menu and notification infrastructure.
- Tool windows collapse and resize independently. Panel sizes, visibility, selected views and layout persist between sessions.
- Opening or closing a tool window never recreates the editor or loses its state. With everything collapsed the editor fills the window.

Default logical sizes (not fixed constraints): toolbar 44, activity bars 43, left panel 260, right panel 305, editor tabs 36, bottom dock 230, status bar 24, interface text 13.

### U5 Global top toolbar

- Left to right: logo, application menu, project or workspace selector, Git branch selector, global search, run configuration selector, Run, Debug, Settings. Stop, restart and execution controls appear when relevant. Compact; adapts to small windows without overlap.
- Application menu: new project or file, open project or workspace, recent projects, close project, save and save all, Power Save Mode, invalidate caches, restart, exit. Existing native file dialogs and platform integrations are used.
- Search Everywhere: files, classes and types, symbols, methods, actions, settings, recent files, workspace search; over the existing search and index services; incremental and cancellable.

### U6 Left activity bar

- Top group: Project, Search, Git. Bottom group: Problems, Debug, Run, Terminal.
- Other implemented tools register entries without permanently cluttering the bar.
- Selecting the active tool collapses its panel; selecting another switches. Selected-state indicator, accessible tooltip, configurable shortcut.

### U7 Project explorer

- Default: a focused, language-aware project view of logical projects, modules, packages, dependencies and source files (a .NET solution shows its projects, not the raw folder tree).
- Compact toolbar: focused project view, all files view, open files view (owner decision 2026-12-11: open documents, grouped by project where possible), Follow Active File (a persistent toggle with a visible selected state), reveal active file, collapse all, more actions. No large view drop-down and no duplicate follow control under the tree.
- Existing file operations, project operations, context menus, dependency management and navigation stay. Large trees expand lazily and are virtualised.

### U8 Editor workspace

- The existing editor is kept and integrated, never replaced for appearance.
- All delivered capabilities share one visual and interaction style: tabs and dirty indicators, split groups, syntax and semantic highlighting, completion, diagnostics and inspections, quick fixes and refactoring, go to definition and references, breadcrumbs, inlay hints and code lenses, breakpoint gutter, inline debugging values, predictive debugging, diff and merge.
- Document state, caret, selection, scroll position, undo history and focus survive changes to the surrounding interface.

### U9 Workspace search

- A left tool window: input, case, whole word, regular expression, file and directory filters, scope, replace, results grouped by file with highlighted matches and counts. A result navigates to the real location. Asynchronous, cancellable, on the existing search services.

### U10 Git

- A left tool window over the existing version-control functionality: repository selection, current branch, staged and unstaged changes, diffs, stage and unstage, commit message and actions, fetch, pull and push, branches, stashes, history, merge and conflict resolution, where supported.
- Always the real repository. Progress and errors shown clearly; destructive operations confirmed. The toolbar branch selector and the tool window share one repository state.
- Version control stays provider-neutral (owner decision 2026-12-09): the tool window is the version-control view with Git as its first provider.

### U11 Right activity bar

- Contextual and auxiliary tools. Initially Database and Notifications; AI assistance, HTTP tools, architecture visualisation and other inspectors where implemented.
- Not every tool is shown automatically: contextual availability and configurable visibility. The right tool window is independent of the left one and the dock.

### U12 Database explorer

- A hierarchical right tool window (data source, database, schemas, tables, views, functions, sequences), adapted to the engine.
- Toolbar: add, edit and remove data source, connect and disconnect, refresh, open SQL console, more.
- Schema inspection, query execution, table browsing and result grids; SQL editors open in the editor workspace. Connections and discovery are lazy and asynchronous. Credentials live in the secure credential store, never in plain workspace settings.

### U13 Notification centre

- A shared notification service and a right tool window: information, success, warning and error; unread indicators, timestamps, dismiss and dismiss all, contextual actions, navigation to files or tools, progress of long operations.
- Sources: builds, indexing, Git, language services, database operations, extensions and other subsystems.
- Transient notifications are used selectively; routine background work does not interrupt. Repeats are deduplicated and history is bounded.

### U14 Bottom dock

- **Problems:** errors, warnings, inspections; filter and group by project or file; source navigation; quick fixes.
- **Run:** active sessions, output and error streams, stop and restart, exit status, several sessions where supported.
- **Terminal:** sessions in tabs, shell selection, create and terminate, existing terminal capabilities.
- **Debugger:** execution controls, call stack, threads, variables, watches, breakpoints, console, evaluate, predictive debugging and other advanced capabilities. Debugger state is consistent across the gutter, inline values, the toolbar and the dock.
- Closing the dock never ends a process or a debugging session.

### U15 Run and debug configurations

- A modal editor: list on the left with create, duplicate and delete; settings on the right (name, project or target, environment, arguments, working directory, runtime or SDK, executable or entry point, terminal or console, tasks before and after launch).
- Configuration types come from language modules and the execution infrastructure; nothing .NET-specific in the shared shell.
- Validated before execution with actionable errors. Persisted through the existing configuration system, separating shared project settings from local machine settings and secrets.

### U16 Settings

- A searchable dialog: category list on the left, page on the right. Categories: General; Appearance; Editor; Languages and frameworks; Extensions; Keymap; Build, execution and deployment; Debugger; Version control; Database; Terminal; AI assistance; Security and workspace trust; Performance; Advanced; and **Experiments** as the last entry.
- Experiments (owner decision 2026-12-11) lists experimental features, each with a real toggle and a plain statement of its state, and planned features that are not implemented yet, shown as unavailable with no control that pretends to work. It is the one place where unfinished capabilities are visible; everywhere else rule 5 keeps them out of the interface.
- Language modules and extensions contribute their settings through the existing configuration infrastructure. Scopes: application, workspace, project, language.
- Settings show the real configuration. Validation, apply, cancel and reset where applicable; changes that need a restart say so.

### U17 Status bar

- Minimal: workspace trust, indexing or analysis state, cursor position, encoding, line endings, language mode, contextual background progress.
- The Git branch is not repeated here. No large permanent boxes, excess labels or invented readiness indicators. Power Save Mode and indexing state show what the subsystems are actually doing.

### U18 Cross-phase integration

- Every delivered phase is integrated: Phase 1 (shell, editor, workspace, navigation, configuration, search), Phase 2 (language intelligence, run configurations, build tools, terminals, debugging, testing, AI), Phase 3 (Git, database, extensions, frameworks, developer tooling), Phase 4 and later (deep indexing, solution-wide intelligence, refactoring, inspections, predictive analysis, maturity) as they arrive.
- The repository and the accepted phase specifications define the inventory. Services are not duplicated across phases. Incomplete features do not block consolidation of working ones. New features join through consistent contribution mechanisms.

### U19 UI architecture

- Shared components: tool windows and activity bars, toolbars and icon buttons, editor tabs, virtualised trees and lists, tables and result grids, search inputs, context menus, modal dialogs, settings controls, notifications, loading, empty and error states, keyboard shortcuts and commands.
- One command registry: toolbar buttons, menus, shortcuts and global search invoke the same actions.
- Presentation state, workspace state, document state and backend service state stay separate. Existing typed interfaces and language-module boundaries are reused. No semantic analysis, indexing, Git, database or execution logic in presentation code.
- No new UI framework, rendering engine, plugin runtime or state-management dependency without a demonstrated need.

### U20 Performance

- Responsive editing during background work; no needless recreation or whole-workbench redraw; expensive tool windows and language-specific interfaces load lazily; large trees, tables and lists virtualised; bounded notification history, output buffers and caches; batched high-frequency events; no redundant requests or duplicated document state; inactive UI resources released without disturbing active tasks; cancellable asynchronous operations.
- Measured before and after: cold and warm start, idle memory, total memory with subprocesses, typing latency, panel switching, large-workspace navigation, search responsiveness, CPU while indexing and while idle. Existing budgets and benchmark infrastructure. Regressions are investigated before acceptance. Results are never invented.

### U21 Accessibility and interaction

- Keyboard navigation, visible focus, accessible names for icon-only controls, tooltips, configurable shortcuts, contrast, high-DPI scaling, modal focus management, Escape closes where appropriate, consistent loading and error feedback. Usable on small displays.

### U22 Sequence

Audit and baseline; tokens and components; shell and layout; project navigation, editor, search and Git; run configurations, terminal, problems and debugger; database and notifications; settings and language-module contributions; remaining features; removal of superseded UI after parity; functional, accessibility, performance and regression testing. The application stays buildable and usable throughout.

### U23 Acceptance

The work is complete when: the application follows the references; all previously delivered functionality is reachable; visible controls invoke real functionality; nothing is simulated; the editor and backend architecture is preserved unless a change is justified; panel state, settings and layouts persist; all tool windows behave alike; language-specific features integrate into the shared interface; existing tests pass and new integration tests cover the critical workflows; performance is measured against the original; superseded interfaces are removed without regression; documentation reflects the final structure.

### U24 Report

At completion: summary of UI changes; features integrated; features incomplete or unavailable; architectural changes and their justification; removed or consolidated components; test results; before and after measurements; remaining defects and follow-up. Visual similarity alone never completes the initiative.

## Rules for every package {#rules}

These apply to every package that adds or changes a view, in any queue, from the date of this plan.

1. **Build on the shell.** A view is a tool window, a dock tab, an editor tab, a modal dialog, a settings page, a toolbar item or a status item of the unified shell. The package's amendment names which. No private window chrome, tab strip, tree, table, menu or dialog implementation.
2. **Tokens only.** Colours, sizes, fonts and spacing come from the design tokens (UI-002). No literal colour or size in a view.
3. **One command path.** Every action is a registered command; toolbar buttons, menus, context menus, shortcuts and Search Everywhere invoke it. A view adds no second entry point with its own logic.
4. **Register, do not hard-code.** Activity-bar entries, tool windows, settings pages, run-configuration types, status items and notification sources are registered through the presentation registry and capability contracts of Phase 3A. Language-specific items come from language modules. Entries have a default visibility and a user-configurable one; a tool with nothing to show (no provider, no capability) is not on a bar.
5. **Real state only.** Every control invokes real functionality and every indicator shows real state. An incomplete capability is absent or marked unavailable with the reason, and is listed on the Experiments page of the settings dialog (U16); nothing is simulated and no success message is shown that was not earned.
6. **Shared feedback.** Long operations report progress through the notification service and can be cancelled; failures are notifications or inline error states with a way forward; loading, empty, error and unavailable states use the shared components.
7. **Editor state is preserved.** Showing, hiding, resizing or switching a view never recreates an editor or loses document state, caret, selection, scroll, undo or focus. Hiding a view never ends a session, process or task.
8. **Lazy and bounded.** A hidden view builds and polls nothing; lists are virtualised; histories and buffers have bounds; service calls are asynchronous and cancellable.
9. **Accessible.** Keyboard reachable, visible focus, role and name in the accessibility tree, tooltip on icon-only controls, Escape closes transient surfaces.
10. **Measured.** A package that changes the shell or a shared component records the U20 measures against the UI-001 baseline in its ledger entry. Numbers stay advisory (AGENTS.md).
11. **Earlier decisions hold.** ADR 0044 (state in `ide-workbench`, egui draws; user text shaped by the editor view; workspace services only through typed asynchronous interfaces), the ownership rules between the queues, provider-neutral version control, trust and approval chrome that is never themeable or contributable, and the no-new-toolkit rule.

## Where each tool lives

Default placement. Views stay movable between docks as today (ADR 0040); this table is the default layout and the reset target.

| Place | Tools | Delivered by |
|---|---|---|
| Top toolbar | Logo, application menu, project selector, branch selector, Search Everywhere, run configuration selector, Run, Debug, contextual Stop and Restart, Settings | UI-005; Phase 3 018 completes the configuration selector |
| Left bar, top | Project, Search, Git (version control) | UI-007, NF-015, NF-019 |
| Left bar, registered | Tests, Local history, others | Phase 3 026, UI-007 |
| Left bar, bottom | Problems, Debug, Run, Terminal (each opens the dock) | NF-015, NF-016, NF-017 |
| Bottom dock | Problems and inspections, Run sessions and task output, Terminal, Debugger workspace, Output, test results, query results, usages and refactoring previews, profiling sessions | NF-015 to NF-017; Phase 3 and Phase 4 packages |
| Right bar | Notifications; Database (when the capability exists); AI assistance; registered contextual tools: Structure, Dependencies, Resources, HTTP, Hierarchies, Architecture | UI-006; P4-028 and P4-029; NF-020; Phase 3 and Phase 4 packages |
| Editor workspace | Documents, diff and merge, SQL consoles, Markdown preview, virtual documents (decompiled and generated sources), flame graphs, HTTP requests | NF-013, NF-014, NF-019, NF-021 and later |
| Modal dialogs | Settings, run and debug configurations, trust and confirmation prompts, data-source editor | NF-023, Phase 3 018, NF-024, P4-028 |
| Status bar | Trust, indexing or analysis state, cursor position, encoding, line endings, language mode, contextual progress | UI-004; P4-004 for real indexing and Power Save state |

## Packages

### New queue: `next-impl/unified-ui/` (UI-001 to UI-008)

Foundation and retrofit. Worked by the owner of the native frontend queue, in the native frontend track, after the NF package in progress when this plan is adopted and **before NF-013**.

| Package | Title | Covers |
|---|---|---|
| UI-001 | Audit, feature inventory and baseline measurements | U2, U18, U20, U22 step 1 |
| UI-002 | Design tokens, Sorite Dark and Light, typography and icons | U3 |
| UI-003 | Shared native components and interaction rules | U19, U21 |
| UI-004 | Shell retrofit: activity bars, tool windows, dock, status bar, persistence | U4, U6, U11, U17 |
| UI-005 | Top toolbar, application menu and Search Everywhere | U5 |
| UI-006 | Notification service, notification centre and shared progress | U13 |
| UI-007 | Retrofit of delivered native views (project tool window, editor chrome, output, palette) | U7, U8 |
| UI-008 | **Checkpoint:** the unified frame | U22 steps 1 to 3 |

### Amended packages (built as we go)

Every package below carries a section "Amendment 2026-12-11: unified UI integration" that names its place in the shell and its specific requirements.

| Requirement | Packages |
|---|---|
| U7 Project explorer | UI-007 (interim, from the project providers that exist); P4-007 to P4-009 (logical project model); P5-006 (polish) |
| U8 Editor workspace | UI-007, NF-013, NF-014, NF-017, NF-019, NF-021; P4-023; P5-012 |
| U9 Workspace search | NF-015; P4-005, P4-018, P4-019 |
| U10 Git | NF-019; Phase 3 037; P4-030, P4-032 |
| U11 Right bar tools | UI-004, UI-006, NF-020, NF-022; Phase 3 028, 030, 034, 036; P4-012, P4-031, P4-038 |
| U12 Database | P4-028, P4-029 (both gated on the owner's approval of database tooling); P5-011 |
| U13 Notifications | UI-006; every package that runs long operations |
| U14 Bottom dock | NF-015, NF-016, NF-017; Phase 3 019, 020, 026, 027, 031 to 033; P4-011, P4-013, P4-016, P4-024 to P4-027 |
| U15 Run and debug configurations | UI-005 (interim selector over what exists); Phase 3 018 |
| U16 Settings | NF-023; NF-022; P4-016, P4-020 to P4-022, P4-035, P4-037; P5-009, P5-010 |
| U17 Status bar | UI-004; P4-004 |
| U5 Power Save Mode, invalidate caches | P4-003, P4-004 (the subsystems do not exist before them; the menu entries appear with them) |
| U20 Performance | UI-001 (baseline), UI-008, NF-018, NF-026, NF-027; P4H-001, P4H-002, P4H-017; P5-018 |
| U21 Accessibility | UI-003, every view package; NF-027; P5-017 |
| U22 step 9 Remove superseded UI | UI-007 and NF-026 (native duplicates); the WebView workbench is kept (owner, checkpoint C) |
| U23, U24 Acceptance and report | Interim reports at UI-008, NF-018, NF-026; final at P5-020 and FINAL-001 |

### Phase 5 becomes the polish phase

[Phase 5](./phase-5.md) keeps its twenty packages and checkpoints, but each now starts from what the earlier packages delivered: it reconciles against this page, finishes what is missing, polishes and verifies. A Phase 5 package that finds its area complete records the evidence and closes without rebuilding.

## Sequence

```mermaid
flowchart TB
  NF12[NF package in progress] --> UI[UI-001 to UI-007]
  UI --> CK{UI-008 checkpoint}
  CK --> NF13[NF-013 to NF-017 on the shell] --> B{NF-018 checkpoint B}
  B --> NF19[NF-019 to NF-025] --> C{NF-026 parity}
  B --> P3[Phase 3 018 on: views built natively on the shell]
  C --> SW[NF-027 switch, NF-028 both frontends kept, NF-029]
  P3 --> P4[Phase 4] --> P4H[Phase 4H] --> P5[Phase 5 polish] --> FIN[FINAL-001 report]
```

While UI-008 waits for the owner, NF-013 may proceed up to the point where it needs a decision the checkpoint could change (it is editor behaviour, not frame design). No other view package starts before the checkpoint is approved.

## Reconciliation with earlier decisions

| Topic | Earlier | Now | Note |
|---|---|---|---|
| Design reference | Architect V3 (colours `#181e27`…, 41 px rails, 35 px tabs, 27 px status bar) | This page and the prototype | P5-001's "design reference needed" blocker is cleared |
| When the design system is built | Phase 5, after Phase 4H | UI-001 to UI-008 now; views built on it as they arrive; Phase 5 polishes | The owner's request of 2026-12-11 |
| Frontend | Phase 5 text still named the WebView stack | Native workbench (ADR 0044) | Already decided on 2026-12-10; the Phase 5 texts are corrected by amendment |
| Left bar | Project, Search, Git, Tests; Debug above Terminal | Project, Search, Git; Problems, Debug, Run, Terminal at the bottom | Tests becomes a registered entry shown when a test provider exists |
| Right bar | AI Assistant, Databases, Structure, Dependencies, Resources | Database and Notifications first; others contextual and configurable | |
| Status bar | Trusted and Index Ready on the left; branch shown | Minimal; no branch; only real state | "Index ready" appears only when an indexing subsystem reports it (P4-004) |
| Settings hub | Preferences, Personalisation, Development, System | The fifteen categories of U16 | |
| Explorer views | Project View, All Files, Open Files | Focused project view, All Files and Open Files as toolbar toggles; no view drop-down | Open Files is kept by owner decision of 2026-12-11, although the prototype does not show it |
| Application menu on macOS | Native menu bar (NF-011 gap: needs the `muda` dependency) | Toolbar application menu on every platform; the native macOS menu bar stays a platform convention | Dependency approval still open |

## Owner decisions, 2026-12-11

1. **Plan adopted**, with UI-008 as a separate owner checkpoint before NF-013 to NF-017 continue.
2. **Database.** The database interface (U12) is built when the feature is implemented, with P4-028 and P4-029. Until then there is no Database entry on the right bar; the planned feature is listed on the Experiments page as not implemented. Approval of the database packages themselves remains the existing Phase 4 gate.
3. **Native only.** The unified interface is built on the native workbench. The frozen WebView workbench is not restyled.
4. **The HTML prototype is the design reference.** No whiteboard sketches are needed.
5. **Fonts and icons.** Keep the existing fonts: no interface font is added. Implement the prototype's icon set (outline icons, one stroke weight). UI-002 records the icons' origin and licence in dependencies.md; no further approval is needed for the icons.
6. **Experiments page.** Settings ends with an Experiments page for experimental and not-yet-implemented features (U16).
7. **Open Files view.** Kept: the project tool window has a third view listing the open documents, grouped by project where possible (UI-007).

## Owner decisions, UI-008 checkpoint (2026-12-11)

8. **Frame approved**, with the seven polish deviations of the checkpoint fixed before NF-013 continues: the Sorite wordmark beside the mark; title-case tool window headings; a green Run and a red Debug icon with disabled and active states; file-type icons registered through language modules with generic fallbacks; editor tab separators and file-type icons; smaller, muted breadcrumbs; no Git branch item on the default status bar. Through shared tokens, components and registries, not view-specific styling.
9. **ADR 0062 accepted** as written. Later views are built on the unified native workbench; Phase 5 stays final polish, consistency and verification.
10. **`muda` approved, macOS only**, as a target-specific dependency of the native application layer: the menu is built from the command registry and key map, keeps dynamic availability, workspace trust and permissions, adds no second handler, shortcut path or state, and records licence, transitive dependencies, binary size and verification. Not in the shared core or on other platforms.
11. **Performance.** The ~5 MiB idle memory increase is accepted provisionally and attributed at NF-018, objectives unchanged; the notification-load benchmark is added at NF-018; review whether the project-discovery fingerprint can give way to an existing revision counter or typed invalidation, without a new abstraction.
12. **Carried.** All pending hardware, accessibility, input-method, security and correctness verification stays; the bidi wrapping defect is fixed before NF-026; run configurations stay after NF-018.

## Evidence

The ledger is `unified-ui-validation.md`, created by UI-001. Amended packages of other queues keep recording in their own ledgers and add a "Unified UI" paragraph to their entry.
