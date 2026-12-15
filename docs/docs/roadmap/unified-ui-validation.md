---
title: Unified UI validation ledger
---

# Unified UI validation ledger

Evidence for the [unified UI integration](./unified-ui.md) queue (`next-impl/unified-ui/`, UI-001 to UI-008): what each package changed, how it was checked, what it measured and what is still open. Packages of other queues that build views on the unified shell record their evidence in their own ledgers and add a "Unified UI" paragraph there.

:::info[Status]

UI-001 to UI-008 are done. The owner approved the UI-008 checkpoint on 2026-12-11 ([decisions](#ui-008-owner-decisions)); the seven polish fixes come next, then NF-013.

:::

## Pending verification

Rows here are added when a package cannot verify something on real hardware, with real assistive technology or with a tester, and are cleared by the package named in the last column. Rows shared with the native frontend (PV-1 to PV-9) stay in the [native frontend ledger](./native-frontend-validation.md#pending-verification).

| Id | What | Why not verified here | Evidence so far | How to verify | Cleared by |
|---|---|---|---|---|---|
| UV-2 | The UI-004 shell in a real window on Windows and macOS (bars, collapse, small windows, layout kept) | Only Linux under Xvfb here; CI runs the kittest suite on the three systems but not a real window | Linux Xvfb screenshots (see UI-004); kittest on three systems in CI | Open the app on each system, walk the bars by keyboard and pointer, shrink the window | NF-027 (a real-window walk-through on each system; still open after UI-008, see [its section](#ui-008-checkpoint-the-unified-frame)) |
| UV-3 | The UI-005 toolbar, Search Everywhere and branch operations in a real window on Windows and macOS, and the macOS key titles (⌘) in menus and tooltips | Only Linux under Xvfb here | Linux Xvfb screenshots (see UI-005); kittest on three systems in CI | Open the app on each system, use every toolbar item by keyboard and pointer, rebind a key | NF-027 (a real-window walk-through on each system; still open after UI-008, see [its section](#ui-008-checkpoint-the-unified-frame)) |
| UV-4 | The UI-006 notification centre, transient notifications and their screen-reader announcements in a real window on Windows and macOS, and with a real screen reader on each system | Only Linux under Xvfb here; live regions are checked in the accessibility tree, not heard | Linux Xvfb screenshots (see UI-006); kittest on three systems in CI | Run a task and a failing build on each system with NVDA, Narrator, VoiceOver and Orca; check errors interrupt and results wait | NF-027 (real window and screen readers, with PV-5; still open after UI-008) |
| UV-5 | The UI-007 Project tool window (three views, Follow Active File, Open Files, breadcrumbs) and the restyled editor tabs in a real window on Windows and macOS, and the project view against real multi-project repositories of each ecosystem | Only Linux under Xvfb here, with small fixtures | Linux Xvfb screenshots (see UI-007); kittest on three systems in CI; fixtures for Rust, .NET, Java, JavaScript and C++ | Open a real repository of each ecosystem on each system; switch views, follow files, use the rows by keyboard and pointer | NF-027 (real window and real repositories; still open after UI-008) |
| UV-6 | The native macOS menu bar (muda): entries, enabled states, check marks, key equivalents that follow the focus, About/Hide/Services/Quit, and that one key press runs a command once | No Mac here; muda's macOS code cannot be linked in this Linux container | The shared menu model and its key filter are tested on every system (`app_menu` tests); the glue type-checks against muda 0.22.2 for `aarch64-apple-darwin` with stand-in types; CI builds the macOS app | On a Mac: open each menu with and without a folder, in the editor, a text field and a dialog; press each listed key once and check the command ran once; rebind a key in Keyboard Shortcuts and check the menu follows | NF-027 |
| UV-1 | The UI-001 baseline on physical machines of the three systems, cold start included | No physical hardware; cold start needs the page cache dropped, which this container cannot do | VM figures below (warm start only) | The [measurement kit](../development/native-benchmarks.md#native-application-and-the-measurement-kit) with `--machine physical` on each system, after a reboot for cold start | NF-027 (with PV-2) |

## UI-001: Audit, feature inventory and baseline measurements

What exists, where it is reached today, where it goes in the unified shell, and what the native and WebView applications cost before any interface change.

### Changed files

- `docs/docs/roadmap/unified-ui-inventory.md` (new, generated) and `docs/docs/roadmap/data/unified-ui-inventory.json` (new): the [feature inventory](./unified-ui-inventory.md).
- `crates/ide-workbench/tests/ui_inventory.rs` (new): fails when a registered command, view, status item, settings section or WebView component has no line, or a line names something no longer registered; regenerates the page with `UPDATE_UI_INVENTORY=1`. `tools/ci/test-tiers.toml` (`ui_inventory`).
- `apps/desktop/src/perf_workloads.rs`: two measurement workloads, `panels` (tool-window switching, 80 steps over eight views in the three docks) and `search` (find in files, four queries). `tools/native-frontend/kit.py`: they are native only (the frozen WebView workbench gains no workloads).
- `docs/docs/adr/0062-unified-ui-reference-and-progressive-delivery.md` (new, proposed), the ADR index, this ledger, the docs sidebar, [native benchmarks](../development/native-benchmarks.md) (the two workloads).

No product behaviour changed.

### Decisions

- **The inventory is data plus generation.** Ids, titles, categories and the WebView's entry points come from the registries (the core's command and presentation registries, the native shell's commands) and from the generated parity list (the WebView page's commands and components). Where a thing is reached natively, its state, its unified place and its package are reviewed data in the JSON file. Hand-written lines cannot drift from the registries: the test fails first.
- **States.** *Working*: the native application reaches it from the model or the core. *Partial*: reached, but drawn by the egui application's older view, or only part of it is there. *Missing*: no native entry point.
- **Unified places** follow the [placement table](./unified-ui.md#where-each-tool-lives). Every registered command is also reached from the palette, which becomes Search Everywhere's actions (UI-005), so the place column names the primary surface.

### The audit

Totals over 176 entries: **117 working, 28 partial, 31 missing** ([inventory](./unified-ui-inventory.md)).

**No native entry point yet** (31): all version-control commands and views (12 commands, history, operations, merge; NF-019), Outline and breadcrumbs, sticky scroll and schema download (NF-014), Markdown preview (NF-021), the Development Environment view (NF-023), contributed declarative views (NF-022), surround with template and the four line commands (NF-013).

**Reached through the egui application's older views** (28 partial): Search, Problems, References, Tasks, Terminal, Debug, AI and the agent, the find bar, the review dialog, Extensions, the Dev Environment list, banners and prompts; the compare dialog stands in for the diff view (disk and local-history copies only); context menus open from the keyboard on Explorer rows only, and splitters resize with the pointer only.

**Duplicate entry points and implementations:**

- The native menu bar is a hand-written list of 80 command ids in `app.rs`, beside the registry's own `MainMenu` metadata, which it ignores. Same commands, two lists. UI-005 replaces it with the application menu built from the registry.
- Notices: the core's notices, the native app's own `notify` and its Workbench output channel are three bounded lists. UI-006 makes them one notification service.
- The status bar's *saved* item repeats the tab's dirty mark (U17 question below).
- *New File* means two things, as in the WebView: the command opens an untitled buffer; the Explorer's *New File…* asks for a name in the folder. Kept; UI-007 labels them distinctly in the project tool window if the owner wants.
- The egui application's older views keep their state outside the workbench model; each is replaced by its view package (NF-013 to NF-023), and the old code is removed there (U22 step 9).

**Disconnected controls:** none found in the native application: every menu item, toolbar button and status item runs a registered command or opens a real view. The prototype's simulated controls (sample files, fake Git state, databases, *Process running (simulated)*, *preview action only* toasts) are not carried over.

**Controls without a service yet** (listed in the [inventory](./unified-ui-inventory.md#planned-controls-without-a-service-yet)): Power Save Mode, invalidate caches, indexing state, database tooling, application restart, close project, a shared recent-projects list, the Git branch selector, run configurations, the notification centre, a tests tool window, and HTTP and architecture tools. None is shown until its package delivers it.

**The settings registry is empty.** The core's presentation registry has no built-in settings sections; settings are `settings.toml`, the theme menu and a few dialogs. NF-023 registers the fifteen categories of U16 and the Experiments page.

### Where the reference and the repository disagree (questions for the owner)

1. **F5.** The prototype's Run button says *Run (F5)*. In both workbenches F5 is *Start or Continue Debugging* (`debug.startOrContinue`) and Run has no default key. Proposal: keep F5 for debugging, give Run its own shortcut (Ctrl+F5 or Shift+F10), and show each on its button.
2. **Status items beyond U17.** The core has thirteen built-in items; U17 lists trust, analysis state, cursor, encoding, line endings, language and progress. Proposal for UI-004: keep trust and AI sharing (trust chrome); move the branch to the toolbar (U17); show *profile*, *schema*, *generated* and *remote connection* only when they have something to say; drop *saved* (the tab shows it) and *revision* (a debugging aid).
3. **Run versus Tasks.** The prototype's bottom dock has *Run* (run sessions). Sorite has tasks (with their runs and output) and debug sessions. Proposal: the Tasks view becomes the Run dock tab, and the left bar's Run button opens it.
4. **Product name in the binary.** The native application's crate and binary are still `axiom-desktop` and `axiom` (checkpoint A asked to reconcile Axiom names). Proposal: the window title, about text and toolbar show Sorite from UI-005; renaming the binary and crate waits for packaging (NF-027), where it matters for installers.
5. **Existing themes.** The specification gives dark tokens and the prototype adds light ones. Proposal for UI-002: Sorite Dark and Sorite Light become the defaults; existing themes keep working by mapping their colours onto the same token roles.

**Owner's answers (2026-12-11):**

1. F5 stays *Start or Continue Debugging*; Run gets its own key. The owner also asked for a key map feature now, so keys and their titles are not hard-coded: delivered in UI-005 (keys and the titles shown on buttons, menus and tooltips come from one key map the person can change).
2. As proposed: UI-004 trims the status bar as listed above.
3. As the mock: the Tasks view becomes the bottom dock's Run tab (UI-004), and the left bar's Run button opens it.
4. Yes: Sorite in the title, about text and toolbar from UI-005; the `axiom` binary and crate are renamed at NF-027.
5. Yes: Sorite Light and Sorite Dark are the defaults (UI-002); existing themes map onto the token roles.

Resolved by the owner's decisions of 2026-12-11: the prototype's Inter and SF Mono fonts are not adopted (existing fonts kept); its icons are; no database entry until P4-028.

### Experiments page (draft for NF-023)

The last settings category (owner decision 2026-12-11). Each entry shows its state in plain words; only entries with a real setting have a control.

| Entry | State | Control | Delivered by |
|---|---|---|---|
| Native renderer (`[native] renderer`: auto, glow, wgpu) | Experimental: the native workbench is not the default yet | Choice, applied at the next start | Exists (NF-004) |
| Caret blink (`[native] caret`: auto, blink, steady) | Experimental, native workbench only | Choice | Exists (NF-004) |
| Predictive debugging (`[prediction] enabled`, per language) | Working; limited to the languages that support it | Switch, per language | Exists |
| Managed tool downloads (`[toolchains] sources`) | Working, off by default; each download is confirmed | Per-source switch | Exists (013C) |
| Read `PATH` from the login shell (`[toolchains] import_login_shell`) | Working, off by default | Switch | Exists |
| Retained editor presenter (`--presenter retained`) | Reference implementation for tests | None (command line only) | Exists (NF-004) |
| Native workbench as the default | Not yet: requires parity and hardware verification | None | NF-027 |
| Database tools | Not implemented | None | P4-028, P4-029 |
| Power Save Mode | Not implemented | None | P4-003, P4-004 |
| Invalidate caches | Not implemented | None | P4-003 |
| Indexing | Not implemented: language servers analyse on their own | None | P4-004 |
| Run configurations | Not implemented: tasks and debug targets are used | None | Phase 3 018 |
| Tests tool window | Not implemented | None | Phase 3 026 |
| Native macOS menu bar | Built after UI-008 (muda, macOS only); not yet checked on a Mac (UV-6) | None | UI-008 polish |

Which of the working entries count as experimental is the owner's call at UI-008; the rest of the interface shows none of the unimplemented ones (rule 5).

### Measurements

See [baseline](#ui-001-baseline).

### UI-001 baseline

The reference point every later package compares with (U20). Advisory, never a gate.

**Conditions.** Virtual machine, 4 vCPU (Xeon 2.1 GHz), 15.7 GiB, Linux 6.18, Xvfb 1920 × 1080 at scale 1, no refresh rate, llvmpipe (Mesa 25.2.8, software rendering). Release builds of both applications from 9f4bff6 (`target/perf`). The native app ran with glow, the mesh presenter and a steady caret. Warm start only: the first run of each app is a cold-ish start and is listed separately; cold start after a page-cache drop is not possible here (UV-1). Command: `xvfb-run -a -s "-screen 0 1920x1080x24" python3 tools/native-frontend/kit.py run --native target/perf/release/axiom --web target/perf/release/sorite-web --tools target/perf/release --machine virtual --runs 3 --workloads open50,tabs,scroll,large,longline,split,multiselect,idle,terminal,panels,search`. Raw file: `data/unified-ui-ui001-kit.json`. Medians of 3 runs; `steps` rows use each app's own marks, so only key-to-pixels has the same boundary for both.

| Measurement | Boundary | Native | WebView |
|---|---|---|---|
| Key to changed pixels, 100 KB Rust (100 keys) | Outside the process (X11) | p50 11.3 ms, p95 14.1 ms | p50 22.2 ms, p95 29.1 ms |
| First pixels after spawn | Outside the process (X11) | 130 ms (text shown 150 ms) | 163 ms (text not detected by `xready`) |
| Start-up, warm | Each app's own mark | 157 ms to first frame presented (750 ms on the first run) | 401 ms to ready (3,512 ms on the first run) |
| Idle memory, whole tree | Process tree (PSS) | 119.9 MiB, 1 process (one reading) | 255.3 MiB, 5 processes (one reading) |
| `open50` per open | Steps | p50 18.5 ms, p95 22.7 ms; PSS 143.0 MiB | p50 64 ms, p95 91 ms; PSS 391.1 MiB |
| `tabs` switch | Steps | p50 8.1 ms, p95 9.6 ms | p50 64 ms, p95 65 ms |
| `scroll` page | Steps | p50 9.2 ms, p95 10.8 ms | p50 40 ms, p95 63 ms |
| `large` open / typing | Steps | 63.9 ms / p50 8.7 ms, p95 10.8 ms | 272 ms / p50 32 ms, p95 33 ms |
| `longline` open / typing | Steps | 28.6 ms / p50 15.8 ms, p95 17.2 ms | 88 ms / p50 32 ms, p95 35 ms |
| `split`, typing in both panes | Steps | p50 11.1 ms, p95 13.0 ms; PSS 162.6 MiB | p50 64 ms, p95 76 ms; PSS 401.6 MiB |
| `multiselect`, 10 carets | Steps | p50 9.6 ms, p95 13.4 ms | p50 24 ms, p95 32 ms |
| `terminal` flood | Steps | 263.5 ms | 259 ms |
| `idle`, 10 s window | CPU from `/proc` | 0.16 CPU s; PSS 122.1 MiB | 0.14 CPU s; PSS 257.6 MiB |
| `panels`, show a tool window (80) | Steps | p50 7.6 ms, p95 9.1 ms; PSS 123.5 MiB | Not measured (no equivalent workload) |
| `search`, workspace text search | Steps | p50 20.4 ms, p95 23.8 ms | Not measured (no equivalent workload) |

Figures from other VM sessions are not compared with these (see checkpoint A's note on VM sessions).

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| Ledger created and in the sidebar | This page; `docs/sidebars.js` |
| One line per implemented capability: commands, entry points in both applications, state, unified place, package | [Inventory](./unified-ui-inventory.md): 122 commands, 13 views, 13 status items, 28 WebView components |
| Features without a native entry, disconnected controls, duplicates, controls without backing | [The audit](#the-audit) |
| Baseline measurements of both applications with conditions | [Baseline](#ui-001-baseline) |
| Design reference and disagreements | The prototype in `docs/static/design/`; [questions](#where-the-reference-and-the-repository-disagree-questions-for-the-owner) |
| Experiments page content | [Draft](#experiments-page-draft-for-nf-023) |
| Proposed ADR | [ADR 0062](../adr/0062-unified-ui-reference-and-progressive-delivery.md) |
| A test that fails when a registered command has no line | `ui_inventory.rs` (checked: removing a line fails with `commands: \`id\` has no line`) |
| No product code changes except measurement workloads | Only `perf_workloads.rs` (two workloads) and `kit.py` |

## UI-002: Design tokens, Sorite Dark and Light, typography and icons

### Changed files

- `crates/ide-workbench/src/model/tokens.rs` (new): colour roles, sizes, spacing, type, shape and motion as data; `sorite_dark()`, `sorite_light()`, `for_theme`, `theme_label`, `editor_theme`, WCAG `contrast` and the pairs it is checked over.
- `crates/ide-workbench/src/model/icons.rs` (new): the prototype's outline icons and the Sorite mark as SVG path data, a small path parser (lines, curves and arcs flattened to polylines), cached once per process.
- `apps/desktop/src/style.rs` (rewritten): tokens to egui visuals, text sizes and spacing; role accessors (`colors`, `sizes`, `spacing`, `syntax`). `apps/desktop/src/icons.rs` (new): stroked icons, the mark, icon-only buttons with a name and a tooltip.
- Every view file of `apps/desktop` moved onto the tokens (shell, explorer, editor host, AI, debug, tasks, workflows, history, labels, app dialogs).
- Tests: `views_use_tokens_only` (lint), `a_theme_switch_restyles_the_chrome_at_once`, token unit tests (contrast, known values, extension themes), `ide-workbench/tests/design_tokens.rs` (generated page), shell scene snapshots regenerated.
- Docs: [design tokens](../development/design-tokens.md) (generated), [themes](../architecture/theming.md), [dependencies](../development/dependencies.md) (icon origin).

### Decisions

- **Tokens are model data; egui only reads them.** They live in `ide-workbench` (toolkit-free). `ide_core::theme` is unchanged, so no shared-crate request was needed.
- **Chrome by kind, editor by theme.** Every theme of a kind (dark or light) shares that kind's chrome tokens. The built-in themes are shown as Sorite Dark and Sorite Light and take their editor surfaces and syntax colours from the reference. An extension theme keeps its own editor colours and cannot restyle chrome, so trust, approval and attribution chrome stays fixed.
- **Contrast changes.** Sorite Light's secondary text changed from `#647087` to `#5c677c`: it scored 4.40 on the panel and 4.24 on the rails, below 4.5. The light success, warning and error colours (the reference gives dark ones only) were chosen to pass on light surfaces. Every pair now passes; the [table](../development/design-tokens.md#contrast) is generated from the tokens.
- **Exception for the owner.** Borders are 1.33 (dark) and 1.23 (light) against the panel. They are decorative separators beside text that carries the meaning, so the 3:1 non-text minimum is not applied. Focus rings pass 3:1 in both themes.
- **Icons are the prototype's**, as path data, stroked at 1.65 per 24 units and tinted from the roles. No icon font, crate or file is loaded. Twelve icons the prototype lacks were drawn in the same grid and stroke. Origin and licence are in dependencies.md.
- **Fonts unchanged** (owner decision). Interface text is 13 points, small 11 and headings 15, on the existing fonts.
- **The lint** reads the view files and fails on a colour constructor, a font size, a numeric inner margin or a float literal other than 0, 0.5, 1 and 2. A number that is not a size carries `// not a size: why`. These are tints, percentiles, unit conversions, a row count, a click tolerance and the editor font setting. A test module at the end of a file is skipped; test-only items inside a file are not.
- **Some sizes changed.** Dialog and field widths that differed by a few points now share tokens. Dialogs are 560 (720 for the diff), fields 180, 320 or 480, and lists 160, 320 or 420. The rail is 43 (U4) instead of 40, and explorer rows are 22 high with a 12-point indent and chevron icons. The bars are now 28 points high.

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| Tokens as data: colour roles, type, spacing, U4 sizes, border, radius, motion | `model/tokens.rs`; [design tokens](../development/design-tokens.md) |
| Sorite Dark default, Sorite Light, contrast checked, changes recorded | `both_themes_pass_contrast_for_every_text_pair`; this section |
| Existing themes map onto roles; switch without restart | `extension_themes_keep_their_editor_colours_and_share_the_chrome`; `a_theme_switch_restyles_the_chrome_at_once` |
| Prototype icon set, origin and licence recorded, no glyph icons | `model/icons.rs` tests; dependencies.md |
| Sorite mark and tagline | Empty editor state (with and without a folder); toolbar mark and about text in UI-005 |
| Fonts unchanged | `style::apply` sets sizes only |
| Every view on the tokens | `views_use_tokens_only` |
| Scene snapshots in both themes | `apps/desktop/snapshots/shell-{dark,light}.scene` regenerated |
| Extension themes still editor-only | Token unit test above; `ide_core::theme` tests unchanged |

### Checks run

`cargo clippy -p axiom-desktop -p ide-workbench --all-targets` is clean. `xvfb-run -a cargo test -p axiom-desktop` gives 83 passed and 4 ignored. `cargo test -p ide-workbench` passes. A real window under Xvfb (1440 × 900, glow, llvmpipe) shows Sorite Dark with the mark in the empty editor. It was checked by screenshot only, not by a person.

### Measurements

Not re-run. UI-002 changes colours and a few sizes and adds an icon cache built once (38 + 12 paths). The U20 figures it could move (idle memory, frame time) are measured at the UI-008 checkpoint against the [UI-001 baseline](#ui-001-baseline).

### Pending verification and limitations

- The scales of 125, 150 and 200 per cent were not checked in a window. The kittest suite runs at scale 1.
- Sorite Light was checked by its contrast table and the light scene snapshot only, not by a screenshot review.
- The toolbar mark and the about text come with the toolbar in UI-005.
- The older views' own layouts (debug, tasks, AI) use the tokens now. They are redrawn in their view packages.

## UI-003: Shared native components and interaction rules

### Changed files

- `crates/ide-workbench/src/model/components.rs` (new): `ViewState` and `Action`, toolbar `overflow` by priority, `Splitter` with `SplitKey` (16-point steps, as the WebView's `Splitter.tsx`; 64 with Shift), `visible` and `GridWindow` (bounded virtualisation, at most 512 rows or columns a frame), `Progress`, `badge`, key-binding spelling.
- `apps/desktop/src/components.rs` (new): every component of the [component table](../architecture/native-frontend.md#shared-components-and-interaction-rules) and the interaction rules; `DialogFocus`.
- `apps/desktop/src/gallery.rs` (new) and `axiom --gallery` (debug builds only); `apps/desktop/src/components_tests.rs` (9 tests, 4 snapshots `apps/desktop/snapshots/gallery-{dark,light}-{1,2}x.scene`).
- The shell uses the components: activity-bar buttons, tool window headers, the tab close button as an icon button, context menus from the keyboard on rail buttons and editor and panel tabs, the docks' resize handles named and moved by keys, and every dialog gives focus back when it closes.
- `style.rs`: buttons show a quiet fill at rest (`badge` role), so a button is visibly a button.
- Docs: [native frontend](../architecture/native-frontend.md#shared-components-and-interaction-rules), [keyboard reference](../guides/keyboard.md#moving-around-the-native-workbench) (new section, generated), limitations, inventory.

### Decisions

- **egui's own resize handle is the splitter.** egui 0.38 already exposes a dock's handle as a focusable *Resize panel* splitter. A second handle would announce two splitters for one edge, so the component names egui's handle after its tool (*Resize Explorer*) and gives it the keys.
- **Keyboard context menus open below the control.** egui's context menu opens at the pointer, which a keyboard user may not have. `components::context_menu` remembers how the menu was opened and anchors it to the control when a key opened it.
- **Focus back after a dialog.** egui drops focus beneath a modal and refuses focus for one frame after it closes. `DialogFocus` remembers the focused widget while no dialog is open and asks for it back for two frames after one closes.
- **Arrow keys on controls.** egui moves focus with the arrows unless a focused control locks them, which takes effect from its second focused frame. Splitters, the grid and the key-binding control lock them.
- **The gallery is a developer page.** Its data is made up and never reaches a workspace; the flag is refused in release builds.
- **Not built, because the inventory does not need them yet:** a settings page layout (NF-023), a tests tree (Phase 3 026) and a database result grid (P4-028). The grid component covers results and tables when those views arrive.
- **Already built and reused:** the editor tab strip (NF-011) is unchanged. It keeps its current height rather than the 36 points of U4, and gets the reference's height and look in UI-004 with the shell retrofit. The explorer's virtualised tree (NF-012) is unchanged.

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| Components in the model and drawn in `apps/desktop` | `model/components.rs` (7 unit tests); `components.rs` |
| Loading, empty, error and unavailable states | `ViewState`; `every_component_is_named_for_assistive_technology` (alert and status roles) |
| Focus ring, tooltips with shortcut, consistent states | `focus_ring`, `icons::button`; toolbar names include the shortcut |
| Escape closes; modal focus trapped and restored | `a_dialog_keeps_focus_inside_and_gives_it_back` |
| Menu key and Shift+F10 | `shift_f10_and_the_menu_key_open_a_context_menu`, `a_focused_tab_opens_its_menu_from_the_keyboard` |
| Splitters by pointer and keyboard | `a_splitter_moves_with_the_keyboard`, `a_dock_resizes_from_the_keyboard` |
| Small windows: overflow by priority, nothing overlaps | `overflow` unit test; `a_narrow_toolbar_moves_low_priority_items_into_a_menu` |
| Toggles and settings controls by keyboard | `toggles_work_from_the_keyboard_and_report_their_state`, `a_key_binding_is_captured_cleared_and_kept_on_escape` |
| Cost proportional to visible rows at a million | `virtualisation_costs_what_is_visible_at_a_million_rows`, `a_grid_draws_only_the_cells_in_view`, `a_grid_of_a_million_rows_builds_only_what_is_in_view` |
| Gallery in both themes at 100 and 200 per cent | `the_gallery_scene_in_both_themes_and_two_scales` |
| Every control named | `assert_every_control_named` over the gallery and the shell |

Inventory lines closed: `ContextMenu` and `Splitter` (partial to working). The NF-011 open gaps for keyboard splitters and menu-key context menus are closed.

### Checks run

`cargo clippy -p axiom-desktop -p ide-workbench --all-targets` is clean. `xvfb-run -a cargo test -p axiom-desktop` gives 94 passed and 4 ignored. `cargo test -p ide-workbench` passes. The gallery was checked in a real window under Xvfb by screenshot only.

### Measurements

Not re-run. The shell's frame gains one memory lookup per dock (its handle) and nothing per row. The gallery is not part of the application's paths. The next comparison against the [UI-001 baseline](#ui-001-baseline) is at UI-008.

### Pending verification and limitations

- The platform accessibility tree check (`a11y_tree_check.py`) runs in CI on the editor, not on the gallery. The gallery's tree is checked through AccessKit in the tests only.
- Explorer rows still open their menu through their own key handling at the pointer's place. They move to `components::context_menu` when the Explorer is retrofitted (UI-007).
- The older views (Search, Problems, Tasks, Terminal, Debug, AI) do not use the components yet. Their view packages and UI-007 move them.

## UI-004: Shell retrofit

### Changed files

- `crates/ide-workbench/src/model/views.rs`: each view has a default for being on its activity bar (`ViewDef::bar`); unified titles (Project, Debug, Run, AI Assistant) and docks (Debug and Run in the bottom dock); `native_default` (260, 305, 230, dock on Problems); `on_bar`, `set_on_bar`, `bar_entries`, `activity_bars`; Reset Layout clears the bar choices.
- `crates/ide-workbench/src/model/layouts.rs`: a layout nobody changed starts as the native default; `Layouts::damaged` from the core's `WorkbenchState::load_checked` (NF-R5).
- `crates/ide-workbench/src/model/shell.rs`: `activity_bars`, `set_on_bar`, and a command for every tool window (`view.toggleProject`, `view.toggleSearch`, `view.toggleTerminal`, `view.toggleHistory`, `view.toggleReferences`, `view.toggleOutput`; Problems, Run, Debug and the assistant already had theirs).
- `crates/ide-workbench/src/model/components.rs`: `fit_sides` and `fit_dock` (small windows); `tokens.rs`: `editor_min_width` 320 and `editor_min_height` 120.
- `crates/ide-workbench/src/model/status.rs`: saved state and the revision are not shown, the profile only when it is not the generic one; the file's encoding and line endings are added.
- `apps/desktop/src/shell_ui.rs`: the two activity bars (`activity_bar`, foot group, the bar's own menu, *Remove from Activity Bar*), the status bar at 24 points, fitted docks; a dock claims its whole size (egui 0.38 sizes a panel to its contents, which shrank a short view's dock and stored the shrunk size; found by the screenshots).
- `apps/desktop/src/components.rs`: `activity_button_on` puts the selected indicator on the right bar's outer edge. `editor_host.rs`: `ViewState::serial`. `app.rs`: the damaged-layout notice. `ui_kit.rs`: `open_sized`.
- Tests: `shell_tests.rs` (`the_activity_bars_open_collapse_and_configure_their_tools`, `shell_operations_keep_the_editor_view_and_running_work`, `a_small_window_keeps_the_editor_and_the_bars`; scene snapshots for collapsed and small windows, `apps/desktop/snapshots/shell-{dark,light}{,-collapsed,-small}.scene`), model unit tests in `views.rs`, `layouts.rs`, `components.rs`, `status.rs`.
- Docs: [native frontend shell](../architecture/native-frontend.md#shell), [ADR 0040](../adr/0040-docked-views-and-workspace-layout.md) amendment (proposed), [design tokens](../development/design-tokens.md), inventory.

### Shared-crate requests

- **NF-R4** (landed by the Phase 3 queue at `9ea43a0`): `WorkbenchLayout::bar`, id → on or off, bounded and clamped like `docks`; old files load with it empty, and the WebView's layout save keeps the stored choices.
- **NF-R5** (landed at `04cc693`): `WorkbenchState::load_checked` gives the reason a stored layout file was not used.

### Decisions

- **Bottom-dock tools sit at the left bar's foot.** The reference puts Problems, Debug, Run and Terminal at the bottom of the left bar; they open their dock tab, and the dock's tab strip still lists every bottom view (References and Output included).
- **Absent, not disabled.** Git (no native view before NF-016) and Notifications (UI-006) have no bar entry yet; the Outline, Development Environment and Markdown Preview views are not offered natively yet (their packages).
- **What is on a bar.** Project, Search, Problems, Debug, Run, Terminal and the AI assistant by default; Local History, References and Output are reached from the bar's menu, the dock tabs, the View menu, the palette and their command. A shown view is always on its bar, so its window can be closed where it is.
- **Debug and Run default to the bottom dock natively.** The WebView keeps its defaults; only moves are stored, so one layout file still serves both.
- **Status bar (Rowan, 02:10Z: as recommended).** Trust and AI sharing stay (trust chrome); saved state (on the tab) and the revision go; the profile only when it is not the generic one; schema, generated file and remote connection only when they apply (already so); the branch stays until UI-005 moves it to the toolbar. Encoding and line endings are added (U17).
- **Small windows.** Right tool window first, then left, down to their minimum (120), then not drawn for that frame; the dock keeps the editor 120 high. Stored sizes are not changed.

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| Default layout and sizes of U4, the two bars' groups | `the_native_default_has_the_unified_sizes_and_reset_keeps_sizes`, `the_bars_hold_the_unified_groups_and_whatever_a_dock_shows`, `the_side_bar_width_is_the_layouts`, scene snapshots |
| Entries only for views that exist | `the_bars_hold_the_unified_groups_and_whatever_a_dock_shows` (unavailable views absent) |
| Selecting the active entry collapses, another switches; independent windows | `the_activity_bars_open_collapse_and_configure_their_tools`, `the_rails_are_reachable_from_the_keyboard`, `rails_collapse_independently` |
| User-configurable bar visibility, move, reorder, reset | `the_user_chooses_what_sits_on_a_bar_and_reset_restores_it`, `docks_follow_the_model_and_the_layout_is_kept_per_workspace` |
| Persistence per workspace; corrupt layout gives the default with a notice | `layout_survives_a_restart_and_is_kept_per_workspace`, `a_damaged_file_gives_defaults` (reason reported), bar choice read back in the activity-bar test |
| No shell operation rebuilds the editor view or ends work | `shell_operations_keep_the_editor_view_and_running_work` (view serial, text, selection, undo, document count across 16 commands, a move and a resize) |
| Status bar of U17, 24 high | `items_follow_the_registry_order_and_the_open_editor`, `the_shell_is_named_for_assistive_technology` |
| A command per tool window | `SHELL_COMMANDS`; the editor test runs each |
| Small windows | `tool_windows_give_way_right_first_and_the_editor_keeps_its_room`, `the_dock_gives_way_before_the_editor`, `a_small_window_keeps_the_editor_and_the_bars`, small-window snapshots |

Inventory: the six new commands added as working; the status lines for saved state, revision and profile record the owner's answer; the views' native entries name their bar.

### Checks run

`cargo clippy -p ide-workbench -p axiom-desktop --all-targets -- -D warnings` is clean. `xvfb-run -a cargo test -p axiom-desktop`: 97 passed, 4 ignored (one run had to be repeated after the disk filled). `cargo test -p ide-workbench`: the library and each test target pass. Real window: Linux under Xvfb, debug build, four screenshots (default dark, everything open dark and light, a 760 by 520 window), in `/mnt/project-files/unified-ui/ui-004-wip-*.png`, shared with the owner in the thread.

### Measurements

Not re-run in this package. Panel switching and collapse are measured by the kit's `panels` workload against the [UI-001 baseline](#ui-001-baseline) at UI-008, with the shell complete.

### Pending verification and limitations

- UV-2: Windows and macOS real windows (above).
- Keys: every tool window has a command; default keys and changing them come with the UI-005 key map. Focus moves between the bars, tool windows, editor and dock with Tab, and between regions with F6 (NF-011).
- A collapsed tool window keeps its view state (`ViewSet::release` exists but no delay policy frees it yet); hidden views build and poll nothing, as before.
- The top toolbar and menu bar are the NF-011 ones until UI-005; the restricted-mode banner is restyled with notifications in UI-006.
- In a small window, a narrow right tool window's header actions crowd its title (seen in the 760 by 520 screenshot); tool window headers move to toolbar overflow in UI-007.
- The editor tab strip keeps its NF-011 height; its reference height and look are UI-007's view retrofit.

## UI-005: Toolbar, application menu and Search Everywhere

### Changed files

- `crates/ide-workbench/src/model/toolbar.rs` (new): the items left to right, the command behind each, when each exists and its priority in a narrow window.
- `crates/ide-workbench/src/model/run.rs` (new): run targets from the core's task list (at most 200, Run tasks first) and what Run, Stop and Restart act on.
- `crates/ide-workbench/src/model/keymap.rs` (new): `FRONTEND_DEFAULTS` (Run Ctrl+F5, Restart Ctrl+Shift+F5, Stop Ctrl+F2, Search Everywhere Ctrl+Shift+A, Project Alt+1, Terminal Alt+F12) and `NativeKeymap`, a per-frame copy of the core's key map. `keys.rs`: `key_title` writes keys the platform's way (symbols, arrows, ⌘ ⌥ ⇧ ⌃ on macOS).
- `crates/ide-workbench/src/model/palette.rs`: Search Everywhere (`Category`, `categories`, `handover`, `symbol_note`); the command palette and quick open constructors open it on Actions and Files.
- `crates/ide-workbench/src/model/vcs_form.rs` (new): the branch selector's repository and groups (`FIRST_GROUPS`), and the operation form (defaults, required arguments, the request). `ide-workbench` now depends on `ide-vcs` for the operation value types, as the WebView session host does.
- `crates/ide-workbench/src/model/shell.rs`: thirteen commands (`run.start`, `run.restart`, `run.stop`, `run.selectTarget`, `search.everywhere`, `app.menu`, `workspace.selectProject`, `vcs.branches`, `app.settings`, `app.keyboardShortcuts`, `app.openSettings`, `app.restart`, `app.exit`), registered with their default keys. `layouts.rs`: opening a folder records it in the recent list.
- `apps/desktop/src/toolbar_ui.rs` (new): the toolbar, its popups, the operation dialog and Keyboard Shortcuts. `app.rs`: the application menu (replacing the menu bar), the new commands, Restart Sorite. `main.rs`: `start_again` (the same program, its window options, the open workspace). `shell_ui.rs`: Search Everywhere's categories, rows and hand-over. `components.rs`: a key binding reads Ctrl from egui's `command` too. `tasks_ui.rs`: the toolchain line wraps.
- Tests: model tests in the files above; `shell_tests.rs` (`the_toolbar_runs_restarts_and_stops_the_selected_target`, `the_toolbar_popups_open_from_their_commands`, `a_narrow_toolbar_keeps_the_menu_and_run_controls`, `the_branch_selector_follows_the_repository`, `keyboard_shortcuts_edit_the_key_map`, Search Everywhere in `the_palette_and_quick_open_work_from_the_keyboard`, the toolbar in `the_shell_is_named_for_assistive_technology`), scene snapshots regenerated; `ui_tests.rs` waits for the Run tool window's toolchain line.
- Docs: [toolbar guide](../guides/toolbar.md) (new), [tasks guide](../guides/tasks.md), [keyboard](../guides/keyboard.md) (regenerated), [native frontend shell](../architecture/native-frontend.md#shell), inventory.

### Shared-crate requests

- **NF-R6** (landed by the Phase 3 queue at `6641e8f`, merged here): `Ide::set_keybinding` (validates, saves, takes the chord from any other command, rebuilds the key map), and default shortcuts on frontend commands (`CommandDescriptor::with_default_shortcut`; they give way to built-in defaults). Until it landed, the defaults were passed to `Keymap::build_with` here; that adapter is gone.
- **NF-R7** (landed at `aa88bc1`, merged here): the startup key map was built before the frontend registered its commands, so an override of a frontend command was reported as an unknown command on every start. The key map no longer warns; the application calls `Ide::check_keybindings` once its commands are registered.
- Recent projects: the core's existing `WorkbenchState::recent`; no request. Restart: a frontend command (`main::start_again`); no request.

### Decisions

- **Run has its own key; F5 stays Debug** (Rowan, 02:10Z). Run is Ctrl+F5, Stop Ctrl+F2, Restart Ctrl+Shift+F5. No key is written in a view: menus, tooltips, the palette and the empty editor take them from the key map, written the platform's way.
- **The key map feature** (Rowan, 02:10Z): Keyboard Shortcuts lists every command with its key and edits it through the core; the change is saved in `settings.toml` and shows at once.
- **The application menu replaces the menu bar.** The everyday file and project entries first, then the old menus as submenus. An entry appears only when its command exists: no Close Project (the core has no way to close a workspace yet), no Power Save Mode or Invalidate Caches (P4-004, P4-003). The native macOS menu bar still needs `muda` (not approved).
- **One search surface.** The command palette, quick open and Go to Symbol open Search Everywhere on their category; there is no second picker. No recent-files or settings category: no provider lists them yet.
- **Branch selector, provider-neutral.** It shows the repository that owns the active file (else the workspace folder) from the core's repository views, the same ones the status bar reads. It lists what the provider offers; groups whose id ends in `branches` or `remote` come first, every other group is in a submenu, so a provider that names its groups otherwise still has every operation. Interactive rebase plans stay in the version-control views. Opening a workspace turns version control on (the selector is its consumer); its discovery runs in the background.
- **Confirmation.** The review step shows the plan, the commands, repository code that may run, warnings and the core's approval text; an operation that needs confirmation runs only from **Confirm and Run** (the host's confirmation, which the core requires). A folder without execution permission cannot run an operation that needs it.
- **Run controls are interim.** The selector lists tasks; Debug keeps the Debug panel's target. Phase 3 018 replaces both with run and debug configurations.
- **Restart Sorite** closes through the unsaved-changes check (cancelling it cancels the restart), then starts the same program with its window options on the same workspace.

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| Items left to right, existing only for what they act on, Stop and Restart while running | `items_exist_only_for_what_they_act_on`, `the_shell_is_named_for_assistive_technology`, scene snapshots |
| Narrow window collapses by priority | `a_narrow_toolbar_keeps_the_menu_and_run_controls_longest` (model), `a_narrow_toolbar_keeps_the_menu_and_run_controls` (kittest, 420 wide) |
| Every item is a registered command with a tooltip, shortcut and accessible name | `every_command_is_registered`, `the_shell_is_named_for_assistive_technology`, `the_toolbar_popups_open_from_their_commands` |
| Keyboard-only use of every item | Run, Restart and Stop by key in `the_toolbar_runs_restarts_and_stops_the_selected_target`; each popup by its command and Escape in `the_toolbar_popups_open_from_their_commands`; Search Everywhere by key in `the_palette_and_quick_open_work_from_the_keyboard` |
| Run, Stop and Restart against a real task | `the_toolbar_runs_restarts_and_stops_the_selected_target` (a real `sleep`/`ping` process, started, restarted, stopped) |
| Branch selector and status bar show the same state after a change outside Sorite | `the_branch_selector_follows_the_repository` (real Git repository, `git checkout -b` outside Sorite) |
| Search Everywhere categories, cancellation, absence, labelled partial results | `search_everywhere_has_categories_and_keeps_the_query`, `all_asks_symbols_after_a_pause_and_cancels_by_replacing`, `the_hand_over_and_partial_symbols_are_labelled`, kittest above |
| Key map: defaults, overrides, edits, platform titles | `frontend_defaults_join_the_core_map_and_overrides_apply_to_them`, `an_edit_through_the_core_reaches_the_native_map`, `keys_are_written_with_their_titles`, `keyboard_shortcuts_edit_the_key_map` |
| Restart keeps the window options and the workspace | `restart_keeps_the_window_options_and_opens_the_workspace` |
| No language-specific field in the toolbar | Targets and their names come from `TaskConfig`; the branch selector reads labels and groups from the provider |

Inventory: the thirteen commands added as working (toolbar); native entries that said "menu bar" now say "application menu".

### Checks run

`cargo clippy -p ide-workbench -p axiom-desktop --all-targets -- -D warnings` is clean; `cargo fmt --all --check` is clean. `xvfb-run -a cargo test -p axiom-desktop` and `cargo test -p ide-workbench` (library and each test target) pass. `python3 -m pytest tools/ci/test_selection.py` passes after the merge. Real window: Linux under Xvfb, debug build: the toolbar, the application menu, Search Everywhere on All and Actions (light theme), the branch selector and the Switch Branch form, and a 560 by 480 window, in `/mnt/project-files/unified-ui/ui-005-wip-*.png`, shared with the owner in the thread.

### Measurements

Not re-run in this package. Search Everywhere reuses the same core calls as the pickers it replaces (the command filter, the core's fuzzy file list, its symbol search), with fewer rows a category in All; the kit's workloads compare it with the [UI-001 baseline](#ui-001-baseline) at UI-008. The toolbar does no work while idle: it reads cached views (repositories, tasks, runs, the key map copy) each frame it is drawn.

### Pending verification and limitations

- UV-3: Windows and macOS real windows and macOS key titles (above).
- Interim run controls: tasks only; Debug uses the Debug panel's target; no run configuration editor (Phase 3 018).
- No Close Project entry until the core can close a workspace; no recent-files or settings category in Search Everywhere until providers exist; no native macOS menu bar (`muda` unapproved).
- Keyboard Shortcuts shows chords as the key map stores them (`Ctrl+F5`) in the editing control and the platform's way in the toolbar and menus; a chord already used elsewhere is taken without asking first.
- Operation progress is reported when the operation ends (a notification), not live; the version-control tool window (NF-016) shows runs in full.

## UI-006: Notification service, notification centre and shared progress

### Changed files

- `crates/ide-workbench/src/model/notifications.rs` (new): `Centre` reads the core's notifications by revision (`pull`: changed entries and the ids still alive), keeps unread marks, the newest-first order, the keyboard selection and the transient queue; `is_transient`, `TransientLevels`, `plain`/`plain_line` (plain-text shaping), `age`, `status_entry` (the status bar's progress).
- `crates/ide-workbench/src/model/{views,shell,events}.rs`: the Notifications view on the right bar (`WINDOW_VIEWS`: a view of the window, not of the presentation registry), the command `view.toggleNotifications`, `Invalidation::Notifications` routed to the view and to `Effects::notifications`.
- `apps/desktop/src/notifications_ui.rs` (new): the tool window (virtualised cards, Dismiss, Dismiss All, actions, Cancel, navigation, keyboard), transient notifications and the window's own messages through `Ide::notify`. `components.rs`: `notification` takes a title, a source and the model's levels (Success added) and is a live region; `level_look`. `app.rs`: the old notice overlay and its list are gone. `shell_ui.rs`: the badge, the status bar's progress, the view. `labels.rs`, `icons.rs`: `show_within`, `button_side`.
- Tests: model tests in `notifications.rs` (14); `notifications_tests.rs` (new, 7); `ui_tests.rs` live-region test on the new component; scene snapshots regenerated (the bell on the right bar).
- Docs: [Notifications architecture](../architecture/notifications.md) (new), [Notifications guide](../guides/notifications.md) (new), [shared contracts](../architecture/platform/shared-contracts.md) (the store, invalidation 1.2), [native frontend shell](../architecture/native-frontend.md#shell), inventory.

Fixes found on the way: `20fa9d0` (a long folder name in the Project header widened a squeezed tool window, so the small-window scene snapshot differed on CI by the temporary folder's random name; the name is now cut; `a_long_folder_name_does_not_widen_the_project_window`), `3b611bb` (the run target selector showed "No run targets" in a fresh folder until the Run tool window asked for discovery; `the_run_target_selector_lists_tasks_of_a_fresh_workspace`). Both regression tests fail without their fix.

### Shared-crate requests

- **NF-R8** (agreed with the Phase 3 owner and landed by them at `f100080` and `083961d`, merged at `83d93c9`): `ide_core::notifications`, a bounded store in the core with `Ide::notify`, progress, finish, `notifications_since`, dismiss, cancel through the operation and actions run as the source; `Invalidation::Notifications` (vocabulary 1.2); `native.transient_notifications` with its schema; `awaited` on the spec. Sources wired: every core notice, task runs, version control runs, toolchain installs, file operations. Left out on purpose by the owner: history restores (a reviewed proposal shows its outcome) and AI runs (the AI panel reports them).

### Decisions

- **The core owns notifications; the window owns attention.** Unread marks, order, selection and what appears transiently are per window; entries, bounds, redaction, actions and cancellation are the core's. A second window (or the WebView) reads the same store.
- **Transient only for errors and awaited outcomes**, at the levels the setting allows; at most three at once; errors stay until dismissed, others 8 seconds; dismissing one leaves it in the centre.
- **Window messages are notifications too** (source `workbench`, awaited, deduplicated by text), so there is one list and one overlay.
- **The centre is a window view.** It is not in the presentation registry (the WebView workbench is frozen and has no centre), so `offered` always offers it.
- **A frontend command named by an action** is checked by the core (`run_notification_action` answers `NotHandledByCore`), then carried out by the window.

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| Notification fields: level, source, title, text, time, actions, target, progress | Core `tests/notifications.rs` (owner); `Item::from_core`; cards in `the_centre_counts_unread_lists_and_dismisses` |
| Sources wired from what exists | Core tests (owner); `a_running_task_reports_progress_and_cancels_from_the_centre`, `a_task_the_person_ran_reports_its_outcome_transiently` (real processes) |
| Centre: newest first, level icon, time, actions, dismiss, dismiss all, badge | `rows_are_newest_first_and_unread_until_seen`, `the_centre_counts_unread_lists_and_dismisses` |
| Activating goes to the target | `actions_run_their_command_and_activation_navigates` (file, line and column), `the_centre_works_from_the_keyboard` (a tool window) |
| Actions run registered commands under the caller's restrictions | `actions_run_their_command_and_activation_navigates`; extension caller in the core's tests |
| Transient only for awaited results and errors; levels setting | `only_errors_and_awaited_outcomes_appear_transiently` (model and application), `the_setting_chooses_the_transient_levels`, `a_transient_notification_shows_once_per_revision` |
| Repeats deduplicated with a count; bounded history | `a_repeat_moves_to_the_top_and_is_unread_again`, `the_list_is_bounded_and_keeps_running_operations`, the `(2×)` row in `the_centre_counts_unread_lists_and_dismisses` |
| Untrusted text bounded, plain, redacted; extensions attributed | `text_is_shaped_as_bounded_plain_text`, `an_extension_is_named_as_the_source`; redaction in the core |
| Status-bar progress opens the centre; cancellation through the operation | `the_status_bar_shows_what_runs`, `a_running_task_reports_progress_and_cancels_from_the_centre` |
| Keyboard-only use; live-region announcement | `the_centre_works_from_the_keyboard`, `keyboard_selection_moves_within_the_list`, `notices_are_announced_to_assistive_technology` |
| Flood of 10,000 from one source | `a_flood_from_one_source_stays_within_the_bound_and_is_fast` (model), `a_flood_from_one_source_stays_bounded_and_typing_stays_responsive` (application) |
| A closed centre costs nothing per notification beyond the store | The centre pulls on `Invalidation::Notifications` only (`pulls` counter checked in the flood test); a hidden view builds no rows |

Inventory: `view.toggleNotifications` added as working; the planned "Notification centre" line now says what is built and what is not.

### Checks run

`cargo clippy -p ide-workbench -p axiom-desktop --all-targets -- -D warnings` is clean; `cargo fmt --check` is clean. `xvfb-run -a cargo test -p axiom-desktop` and `cargo test -p ide-workbench` pass. Docs `npm run build` passes. Real window: Linux under Xvfb, debug build, a small Cargo project run from the toolbar: the centre after a successful run (dark and light), a failed build (error card and transient notification), and a transient success, in `/mnt/project-files/unified-ui/ui-006-*.png`, shared with the owner in the thread.

### Measurements

Advisory, debug build, Linux VM under Xvfb, kittest (not a real window): with 10,000 notifications from one source reported, then the centre open, the slowest of 20 typed keys took 4.1 to 4.4 ms over three runs (each key is one frame: input, layout, the visible cards). The centre held 500 entries, the core 500. Not compared with the [UI-001 baseline](#ui-001-baseline) yet: the kit's workloads have no notification load; UI-008 adds one.

### Pending verification and limitations

- UV-4: Windows and macOS real windows, and real screen readers (above).
- No operating-system notifications, no persistence across restarts, no grouping by source (folding by key only).
- Language server starts, AI runs and history restores do not notify (their views report them); a server crash or extension failure arrives through its core notice.
- A settings change to `native.transient_notifications` is applied at the next change of notifications, not at once.

## UI-007: Retrofit of delivered native views

The views delivered before the unified shell, on it: the Project tool window with its three views, the editor's tabs and breadcrumbs, and the bottom dock's header.

### Changed files

- `crates/ide-workbench/src/model/explorer.rs`: `View` (Project, All Files, Open Files) with `set_view`, `load_options`/`save_options` (`explorer.view`, `explorer.follow` in the layout's options); logical rows (`Kind`: root, project, group, target, reference, fact, note, document) with keys whose path starts with `/`, so focus, expansion, keys and menus work alike in every view; `refresh_with` reads the tab model for Open Files; `follow_active` (selects without taking keyboard focus: `scroll_requested`), `reveal_active`, `collapse_all`, `document_of`. Rows that start open (folders of the focused view, projects, groups of open files) are kept in a `collapsed` set.
- `crates/ide-workbench/src/model/breadcrumbs.rs` (new): the active file's places, project folders marked, bounded to `MAX_CRUMBS` (8). `tokens.rs`: `breadcrumbs` size (28).
- `apps/desktop/src/shell_ui.rs`: the Project tool window's toolbar (`explorer_tools`; as many buttons as fit in priority order, every command in the view's menu) and its view; `HeaderPart` lets a view put its own controls in the shared header; a view with its own toolbar has Close in its menu, as the prototype draws it. Editor tabs (`editor_tab`): the `editor_tabs` height, flush, the selected tab on the editor's background with an accent line, a pin, a close button inside the tab that shows a dot for unsaved changes; one `tab_menu`. `breadcrumb_row`. The bottom dock's tab row is the header's height and has the shown view's menu.
- `apps/desktop/src/explorer.rs`: logical rows (icons, details, the pin, a close button on open documents), their menus (an open document's is the tab menu), and the actions they ask for. `app.rs`: the Explorer is made from the workspace's layout options (`explorer_for`); the empty editor names the Project tool window.
- Tests: `crates/ide-workbench/tests/project_views.rs` (new, 7), breadcrumbs model tests (2), `apps/desktop/src/project_window_tests.rs` (new, 4); `explorer_tests.rs` ported (below); shell tests and scene snapshots updated. `examples/explorer_scale.rs` measures the focused view and Follow Active File.
- Docs: [Project tool window guide](../guides/project-tool-window.md) (new, with the interim view's limitations), [design tokens](../development/design-tokens.md), inventory.

Fix on the way: `0859882` (the key map test searched for `Ctrl+F5`, which the core writes `Cmd+F5` on macOS; extended CI 48722343835 on macOS).

### Shared-crate requests

- **NF-R9** (agreed with the Phase 3 owner and landed by them at `b07a5e7`, merged at `5dc867e`): `WorkbenchLayout::options`, small per-view option values kept per workspace (at most 32, keys and values at most 64 bytes, no control characters, unknown keys kept; the WebView's layout save carries them over).

### Decisions

- **One tree, three views.** The focused view and Open Files are views of the same Explorer model, not separate widgets: expansion is shared (a folder open in one view is open in the others), and the keyboard, menus, virtualisation and accessibility of the NF-012 tree hold in all three.
- **The focused view is the default**, as in the prototype. A folder no provider describes shows a note and its files, so nothing is hidden by the default.
- **Interim project data is what the providers report, no more.** Targets, their kind, frameworks and direct references, and unresolved facts are shown as reported; package-registry dependencies are not listed (the providers do not read them without a build). P4-007 to P4-009 replace the source, not the view.
- **Follow Active File never takes keyboard focus** and opens only the folders between the file's project (or the workspace folder) and the file; Reveal Active File does the same once and focuses the row.
- **The toolbar degrades to the menu.** At the default width the three views and Follow fit; Collapse All and Reveal join them as the tool window widens. The menu always has every command, so nothing is lost when narrow (this closes the UI-005 note about crowded headers for this view).
- **Open Files closes a document in every group** that shows it, since its row stands for the document; Pin and Split act on the first group that shows it. The tab strip's menu and the row's menu offer the same three commands.
- **Older panels stay where UI-004 put them** (Search, Debug, AI, Problems, References, Tasks, Terminal, Development Environment): each is drawn with tokens (the `views_use_tokens_only` test covers them) and is listed in the inventory with the NF package that replaces it. None was found doing less than it shows, so none is marked unavailable.
- **No duplicate entry points were found** by the inventory for these views; the explorer header's New File and New Folder buttons moved into the view's menu (also on every folder's row menu).

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| Header toolbar: three views, Follow (persistent, visible state), reveal, collapse, more; no drop-down, no footer | `the_focused_view_shows_the_project_and_the_toolbar_its_state`, `a_long_folder_name_does_not_widen_the_project_window` (toolbar stays inside the tool window), screenshots |
| Focused view from the providers; honest fallback | `a_rust_workspace_shows_its_packages_targets_and_files`, `every_ecosystem_with_a_provider_shows_a_project` (Rust, .NET, Java, JavaScript, C++), `a_folder_no_provider_describes_says_so_and_shows_its_files` |
| All Files is the unfiltered tree | `a_folder_no_provider_describes_says_so_and_shows_its_files`; the NF-012 tests in `tests/explorer.rs` and `explorer_tests.rs` run on All Files |
| The choice persists per workspace | `the_view_and_follow_are_stored_as_layout_options`, `the_view_choice_is_kept_per_workspace` (reopens the workspace) |
| Open Files from the tab model, grouped, dirty and pinned, close, tab menu | `open_files_come_from_the_tab_model_grouped_by_project_or_folder`, `follow_selects_the_active_file_and_open_files_lists_the_tabs` |
| Follow Active File expands only the path | `follow_active_file_opens_only_the_path_to_the_file`, `follow_in_the_focused_view_opens_the_project_and_the_folders_inside_it`, `explorer_scale` (200 of 1,000,200 entries' folders: one opens) |
| File operations, multi-root, trust, version control and ignore badges, menus, history, drag and drop keep working | `explorer_tests.rs` (7, unchanged apart from the view) and the history tests pass; file rows of every view are the NF-012 rows |
| Editor chrome: tab strip 36 high, dirty and pinned, split groups, breadcrumbs, empty state | `breadcrumbs_reveal_places_and_tabs_mark_changes`, `tab_titles_are_laid_out_by_the_editor_layout` (a long title still cut within `max_tab`), `the_shell_is_named_for_assistive_technology`, scene snapshots; breadcrumbs model tests |
| Output and other bottom views with the shared header | Scene snapshots (`Problems view actions` in the dock's header row) |
| Older panels placed, restyled, listed with their package | `views_use_tokens_only`; inventory lines (Search NF-015, Debug NF-017, AI NF-020, Problems NF-015, References NF-014, Tasks and Terminal NF-016) |
| Tree virtualisation at a million entries | `explorer_scale` below |

Ported tests, with the reason: `explorer_tests.rs` now opens the All Files view first (its tests are about the file tree; the focused view has its own tests); `the_side_bar_width_is_the_layouts` finds the splitter by the view's menu button (the Project tool window has no Close button in its header); `a_focused_tab_opens_its_menu_from_the_keyboard` asks for the tab by its role (Follow Active File lists `main.rs` in the tree too); `a_long_folder_name_does_not_widen_the_project_window` checks the header's buttons in both views (the folder's name is now shown in All Files only). `tests/explorer.rs` and `explorer_scale` construct the All Files view explicitly.

Inventory: the Explorer view and component, Output, and the file and editor commands reached from the Project tool window's menus and the tab menu are updated; every line marked UI-007 is closed by this package.

### Checks run

`cargo clippy -p ide-workbench -p axiom-desktop --all-targets -- -D warnings` and `cargo fmt --all --check` are clean. `xvfb-run -a cargo test -p axiom-desktop` (117 passed, 4 ignored) and `cargo test -p ide-workbench` pass. Docs `npm run build` passes. Real window: Linux under Xvfb, debug build, a small Cargo project: the focused view (dark), its targets (light), Open Files with the restyled tab strip and breadcrumbs (dark), in `/mnt/project-files/unified-ui/ui-007-*.png`, shared with the owner in the thread.

### Measurements

`cargo run --release -p ide-workbench --example explorer_scale -- 200 5000`, virtual machine, 4 vCPU, Linux, rustc 1.97.0, release build, no window (model only). Advisory; compared with the NF-012 figures in the [native frontend ledger](./native-frontend-validation.md):

| Measure (1,000,200 rows) | NF-012 | UI-007 |
|---|---|---|
| Flattening all rows after a change (All Files) | 73 ms (max 99) | 69.8 ms (max 74.8) |
| Flattening, focused view (no provider: the note and the same rows) | | 61.6 ms (max 66.2) |
| One screen of 50 rows | 0.013 ms (p95 0.019) | 0.014 ms (p95 0.019) |
| Follow Active File to the last file, everything collapsed | | 0.5 ms, 5,200 rows shown after (one folder opened) |
| Resident memory after listing | 277 MiB | 276 MiB |

The other U20 measures (start, idle, typing, panel switching) are not affected by a model change of the tree and are taken again by the UI-008 checkpoint.

### Pending verification and limitations

- UV-5 (above): real windows on Windows and macOS; real repositories.
- The focused view lists no package-registry dependencies; depth differs by ecosystem; a nested project is listed at the top level as well as among the outer project's files (see the [guide](../guides/project-tool-window.md#what-the-project-view-can-and-cannot-know)).
- Gutter change markers (lines changed against version control) are not drawn yet; NF-013 adds them with the gutter's other marks. Line numbers, breakpoints, the debugger's position and predictions are drawn as before.
- The breadcrumbs name places, not symbols; symbol crumbs come with NF-014's document symbols.
- A narrow Project tool window keeps Collapse All and Reveal Active File in its menu only.


## UI-008: Checkpoint, the unified frame {#ui-008-checkpoint-the-unified-frame}

The foundation queue's stop for the owner: tokens, components, shell, toolbar, notifications and the retrofitted views running together, compared with the prototype and with the [UI-001 baseline](#ui-001-baseline). No new functionality.

### Changed files

- `crates/ide-workbench/src/model/explorer.rs` (`ef6967a`, the one product change, a fix found by this checkpoint's measurements; below).
- `apps/desktop/src/explorer_tests.rs`: the Local History test waits for the file's tab (a race seen once on the Windows runner; below).
- `crates/ide-process/tests/outbound.rs` (`7f7572d`, the Phase 3 owner's fix `ed814e3` for the Windows outbound test reset, taken so this checkpoint's extended run can be green; their branch carries the same change).
- `docs/docs/roadmap/data/unified-ui-ui008-kit.json` (new, raw measurements), this section, the pending verification rows above, [unified UI plan](./unified-ui.md) (open decisions), the queue's task file and README line (removed).

### Review of UI-001 to UI-007

| Package | Commits | What it delivered | Found at review |
|---|---|---|---|
| UI-001 | `9f4bff6`, `27e2c0e` | Inventory generated from the registries with a coverage test, audit, baseline of both applications, proposed ADR 0062, `panels` and `search` workloads | Nothing open |
| UI-002 | `02d44c1` | Tokens (Sorite Dark and Light), contrast checks, the prototype's icons | Nothing open |
| UI-003 | `c3a1b56` | Shared components and interaction rules (buttons, lists, trees, menus, dialogs, empty, loading and error states) | Nothing open |
| UI-004 | `843014a` (fix `20fa9d0`) | Two activity bars, unified tool windows and bottom dock, minimal status bar | Fixed in package: a squeezed Project window lost width to its folder name |
| UI-005 | `c2b639d`, `1db782c` (fixes `3b611bb`, `2b2d5d6`) | Toolbar, application menu from the registry, Search Everywhere, branch selector, run controls, editable key map | Fixed in package: a fresh folder showed "No run targets" until discovery was started elsewhere; macOS key symbols needed a font |
| UI-006 | `b30117a`, `5fd0720` | Notification centre and transient notifications on the core's notification service (NF-R8), shared progress | Nothing open |
| UI-007 | `339662d`, `b7c1792`, `b0811d3` (fixes `0859882`, `a6cb1da`) | Project tool window (focused project, all files, open files), Follow Active File, editor tabs and breadcrumbs, bottom dock header | **Performance regression, fixed here** (`ef6967a`, below) |

Code changed since the UI-001 baseline in `apps/desktop` and `crates/ide-workbench`: 65 files, 13,661 lines added, 1,191 removed. Shared crates were changed only through the agreed requests NF-R6 to NF-R9, landed by the Phase 3 owner.

### The regression and its fix

The first measurement of this checkpoint (release build of `b0811d3`, `data` not kept: superseded) showed typing in a large file at p50 10.7 ms (baseline 8.7), opening 50 files at p50 20.0 ms (18.5), switching tabs at p50 8.9 ms (8.1) and start-up to the first frame at 168.5 ms (157). Cause: to decide whether the Project and Open Files views were stale, `Explorer::refresh_with` cloned the core's whole project discovery report every frame. It now compares a 64-bit fingerprint of the state, ids, roots, languages, providers and targets (`projects_fingerprint`, `ef6967a`); the views still rebuild on every change to what they show (`project_views.rs`, 7 tests, and the desktop tests pass). The table below is the release build after the fix.

### Measurements (U20)

**Conditions.** As the [UI-001 baseline](#ui-001-baseline): the same virtual machine, 4 vCPU (Xeon 2.1 GHz), 15.7 GiB, Linux 6.18, Xvfb 1920 × 1080 at scale 1, llvmpipe (software rendering), native application release build from `7f7572d` in `target/perf` with glow, the mesh presenter and a steady caret. Warm start only (UV-1). Native only: the WebView workbench is frozen and unchanged since the baseline, so it was not measured again. Command: `xvfb-run -a -s "-screen 0 1920x1080x24" python3 tools/native-frontend/kit.py run --native target/perf/release/axiom --tools target/perf/release --machine virtual --runs 3 --workloads open50,tabs,scroll,large,longline,split,multiselect,idle,terminal,panels,search`. Raw file: `data/unified-ui-ui008-kit.json`. Medians of 3 runs. Advisory; a virtual machine, not hardware.

| Measurement | Boundary | UI-001 baseline | UI-008 |
|---|---|---|---|
| Key to changed pixels, 100 KB Rust (100 keys) | Outside the process (X11) | p50 11.3 ms, p95 14.1 ms | p50 10.5 ms, p95 12.9 ms |
| First pixels after spawn | Outside the process (X11) | 130 ms (text 150 ms) | 112 ms (text 133 ms) |
| Start-up, warm, to first frame presented | App's own mark | 157 ms | 153.9 ms (runs: 126.6, 156.9, 153.9) |
| Idle memory, whole tree, after 12 s | Process tree (PSS) | 119.9 MiB, 1 process | 124.9 MiB, 1 process (127,896 KiB) |
| `open50` per open | Steps | p50 18.5 ms, p95 22.7 ms; PSS 143.0 MiB | p50 17.1 ms, p95 20.4 ms; PSS 148.4 MiB |
| `tabs` switch | Steps | p50 8.1 ms, p95 9.6 ms | p50 7.7 ms, p95 9.7 ms |
| `scroll` page | Steps | p50 9.2 ms, p95 10.8 ms | p50 9.1 ms, p95 11.0 ms |
| `large` open / typing | Steps | 63.9 ms / p50 8.7 ms, p95 10.8 ms | 65.5 ms / p50 8.6 ms, p95 10.9 ms |
| `longline` open / typing | Steps | 28.6 ms / p50 15.8 ms, p95 17.2 ms | 26.8 ms / p50 15.2 ms, p95 17.2 ms |
| `split`, typing in both panes | Steps | p50 11.1 ms, p95 13.0 ms; PSS 162.6 MiB | p50 10.0 ms, p95 12.5 ms; PSS 167.7 MiB |
| `multiselect`, 10 carets | Steps | p50 9.6 ms, p95 13.4 ms | p50 9.6 ms, p95 12.8 ms |
| `terminal` flood | Steps | 263.5 ms | 252.4 ms |
| `idle`, 10 s window | CPU from `/proc` | 0.16 CPU s; PSS 122.1 MiB | 0.13 CPU s; PSS 127.1 MiB |
| `panels`, show a tool window (80) | Steps | p50 7.6 ms, p95 9.1 ms; PSS 123.5 MiB | p50 6.5 ms, p95 8.0 ms; PSS 128.0 MiB |
| `search`, workspace text search | Steps | p50 20.4 ms, p95 23.8 ms | p50 18.2 ms, p95 21.2 ms |

**Reading.** Every timing is at or under the baseline within the run-to-run spread of this machine. Memory is about 5 MiB higher once the application has been open a few seconds (idle 124.9 against 119.9 MiB, and 4 to 6 MiB on each workload's peak). At the start of each workload, a second after launch, the process holds 119.4 to 120.0 MiB, the baseline's idle figure; the extra appears after start-up. The likely cause, not proven by an allocation profile: since UI-005 the toolbar starts project discovery and reads the repository's branch and status for the workspace as soon as it opens (before, that waited for a view that needed it), and UI-002's icon cache and UI-006's notification store are filled once. It stays well inside the 150 MiB idle objective. An allocation profile at NF-018 (checkpoint B) attributes it.

Not measured here: cold start (UV-1), total memory with language servers (the kit's workloads start none), CPU while a language server indexes, and a notification load (UI-006 said this checkpoint would add one; it was not added: the kittest figure in UI-006 stands, and the workload moves to NF-018).

### Beside the prototype

Real window, Linux under Xvfb, release build, a small Cargo project with `src/main.rs` open, at 1600 × 1000 logical pixels, scales 1 and 2, Sorite Dark and Sorite Light. The prototype rendered by Chromium (Playwright) at the same size and scales. Files (shared with the owner in the thread): `/mnt/project-files/unified-ui/ui-008-side-by-side-dark.png`, `ui-008-side-by-side-light.png` (prototype left, application right, scale 1), `ui-008-app-dark-x2.png`, `ui-008-app-light-x2.png`, and the prototype's shell, notifications, search and dock in both themes and scales in `ui-008-prototype/`. Earlier packages' screenshots of the notification centre, Search Everywhere, the toolbar menus and the Project tool window's views are in the same folder (`ui-005-*`, `ui-006-*`, `ui-007-*`).

Deviations, deliberate (with the reason):

| Surface | Prototype | Application | Reason |
|---|---|---|---|
| Right bar | Database, notifications | AI, notifications | Owner decision 2 (no Database entry before P4-028); the AI tool window is a real feature placed on the right bar by the [placement table](./unified-ui.md#where-each-tool-lives) |
| Search field | "Search everywhere", Ctrl K | "Search", Ctrl+Shift+A | Key titles come from the editable key map (owner decision of 2026-12-11), whose default for Search Everywhere is Ctrl+Shift+A |
| Run selector | A bordered "Development" run configuration | A run target ("cargo run --bin demo") | Run configurations are Phase 3 018 (ADR 0063), adopted natively after NF-018 by the owner's decision |
| Project tool window toolbar | Two buttons and a menu | Three view buttons, Follow Active File, a menu | Owner decision 7 (the Open Files view); every command is also in the menu |
| Selected row | Filled row | Filled row and a focus outline | U21: visible keyboard focus |
| Left bar, bottom | Terminal, Problems, Debug, Run | Problems, Debug, Tasks, Terminal | No Run tool window yet (018 and NF-015); Tasks is the real tool today |
| Status bar | Trusted, Index ready, cursor, encoding, language | Trusted, sharing, Git, cursor, language, language server, indentation, encoding, line ends | No indexing service (Experiments page); the other items are real core status items |
| Editor gutter | Breakpoint column always shown, "No errors" badge | Line numbers; breakpoints and diagnostics as the debugger and language server report them | NF-013 (gutter marks) and NF-016 (problems summary) |

Deviations not yet matched (polish, no reason other than not done):

| Surface | Prototype | Application |
|---|---|---|
| Top bar | Mark and "Sorite" wordmark | Mark only |
| Tool window title | "Project", title case, bold | "PROJECT", small capitals |
| Run and Debug buttons | Green icons | Neutral icons |
| Files in the tree and on tabs | A file-type icon (C#, JSON, …) | No file-type icon |
| Tabs | Separated, with a file-type icon | Flush, text only |
| Breadcrumbs | Smaller, muted | Body size, with place icons |
| Status bar | No branch (the [plan](./unified-ui.md) keeps it minimal) | The core's Git item ("Git master · 4 changed") repeats the toolbar's branch |

### Inventory status

196 entries: **139 working, 26 partial, 31 missing** (UI-001: 176 entries, 117, 28, 31; 20 entries were registered since). Every partial or missing line names its package ([inventory](./unified-ui-inventory.md)): NF-019 version control (15 missing, 1 partial), NF-013 editor commands (5, 1), NF-014 outline, sticky scroll and schemas (5, 2), NF-021 Markdown preview (3 missing), NF-022 contributed views (1, 1), NF-023 Development Environment (2, 2); partial only: NF-015 (4), NF-016 (4), NF-017 (2), NF-020 (3, and one with NF-024), NF-024 (1), Phase 3 018 (1), UI-003 with NF-024 (1), UI-004 (1), UI-004 with UI-005 (1). Planned controls without a service are absent and listed on the Experiments page draft (UI-001).

### Security and correctness

- **No control bypasses the core.** Toolbar buttons, the application menu, context menus, shortcuts and Search Everywhere run registered commands through `execute_command_in`, which applies the access classes (ADR 0053); the UI packages added no command handler of their own outside the registry. The access-class fixture (`ide-core/tests/fixtures/access-classes.txt`) was not changed by any UI package.
- **Trust and approval stay in the core.** The trust item and prompts read the core's state; themes reach colours only through tokens (`views_use_tokens_only`).
- **Bounds.** Notifications 500 in the centre and in the core; breadcrumbs 8; layout options 32 entries of at most 64 bytes (core-enforced); the explorer's rows are virtualised (1,000,200 rows measured in UI-007); Search Everywhere's results 50 a category and 8 a category in All, queries 512 bytes (`palette.rs`).
- **Logical rows never reach the disk.** Project, target, group and open-document rows have keys outside the file system (`Key::is_logical`); `to_local` returns nothing for them, so no file operation can resolve them to a path (`project_views.rs` asserts it for a project row of each ecosystem; the other kinds share the key form).
- **Correctness carried.** No critical correctness, security or data-loss issue is known in UI-001 to UI-007. Still open from before: the NF-002 bidi wrapping defect (5 of 300 seeds), deferred by the owner to before NF-026.

### CI

Extended run on `7f7572d`, this checkpoint's code: see [CI results](#ui-008-ci-results). Earlier extended runs in this queue: `48722343835` on `2b2d5d6` (macOS key map test, fixed `0859882`), `48729425111` on `b0811d3` (macOS key map test again, fixed `a6cb1da`; Windows `ide-process` outbound reset, fixed by the Phase 3 owner at `ed814e3`).

### Local checks

`cargo fmt --all` clean; `cargo clippy -q -p ide-workbench -p axiom-desktop --all-targets -- -D warnings` clean; `cargo test -q -p ide-workbench` all pass; `xvfb-run -a cargo test -q -p axiom-desktop` 117 passed, 4 ignored; `cargo test -q -p ide-process --features outbound --test outbound` 7 passed. Linux VM, rustc 1.97.0.

### Interim report (U24)

- **Summary of UI changes.** The native workbench now has Sorite Dark and Light from tokens, the prototype's icons, shared components, two activity bars with unified tool windows and a bottom dock, a toolbar with the application menu, Search Everywhere, branch selector and run controls, an editable key map, a notification centre with transient notifications and shared progress, and the Project tool window with three views, Follow Active File, restyled editor tabs and breadcrumbs.
- **Features integrated.** 139 of 196 inventory entries are reached natively from the model or the core.
- **Incomplete or unavailable.** 26 partial (drawn by older egui views) and 31 missing, each with its package (above); planned controls without a service are absent and listed on the Experiments page draft.
- **Architectural changes and their justification.** ADR 0062 (proposed): the prototype is the visual reference, the native workbench the only target, delivery is progressive under the eleven rules. Shell state lives in `ide-workbench` (ADR 0044); shared-crate changes came as NF-R6 to NF-R9 (key map defaults, key map checks, notification store, layout options), each agreed with and landed by the core's owner.
- **Removed or consolidated.** The hand-written native menu list (UI-005: the application menu comes from the registry); the native app's own notice list and Workbench channel (UI-006: one notification service); the Explorer header's own buttons (UI-007: the Project tool window's toolbar and menu).
- **Test results.** Local above; CI below. New suites in this queue: `ui_inventory`, `design_tokens`, `project_views` in `ide-workbench`; `components_tests`, `notifications_tests`, `project_window_tests` and the extended `shell_tests` in the desktop application.
- **Before and after measurements.** The table above.
- **Remaining defects and follow-up.** The polish deviations above; ~5 MiB idle memory to attribute (NF-018); a notification load workload (NF-018); UV-1 to UV-5; the NF-002 wrapping defect (before NF-026).

### Owner decisions needed

| | Decision | Recommendation |
|---|---|---|
| A | Approve the frame, or list changes | Approve. Do the seven polish deviations above as `ui(fix)` commits before NF-013 continues (wordmark, title case, coloured Run and Debug, file-type icons registered by language modules, tab separators, breadcrumb size, the Git status item hidden by default): each is small and would otherwise be copied by every later view |
| B | Accept ADR 0062 (proposed at UI-001) | Accept as written |
| C | Run configurations in the toolbar | Already settled: the owner accepted Phase 3 018 (ADR 0063, with amendments) and placed its native configuration editor and toolbar after UI-008 and NF-018. Until then the run selector shows run targets, as today |
| D | Approve the `muda` dependency for the native macOS menu bar (NF-011 gap) | Approve for macOS only. MIT or Apache-2.0, maintained by the Tauri project, already shipped in the WebView production build (`apps/desktop-web/src-tauri`, muda 0.22.2); without it the macOS application has an in-window menu only |

### CI results {#ui-008-ci-results}

- **Extended run `48736059013` on `7f7572d`: green on Linux, macOS and Windows**, real toolchains included. The Windows Rust job failed once: `local_history_compares_and_restores_through_review` looked for the Local History view three frames after asking to open a file, and on the Windows runner the background read had not finished (the view said "Open a file to see its history."). It passed on the re-run of that job. The test now waits for the file's tab before it looks (the same wait the other desktop tests use); this is a test race, not a product defect, and nothing is weakened.
- **Push run `48736060424` on `7f7572d`: green**, with the unsigned native dev builds for the four targets (run artefacts only, 14 days, no signing): `sorite-native-experimental-x86_64-unknown-linux-gnu`, `-x86_64-pc-windows-msvc`, `-aarch64-apple-darwin`, `-x86_64-apple-darwin`. WebView dev builds for the same targets are in the same run.

### Dev builds

The four native archives above are built from the checkpoint's code; `ui(008)` adds the test wait and docs only.

### Pending verification and limitations

- UV-1 to UV-5 stay open (rows above): no real-window walk-through on Windows or macOS was possible here; CI's accessibility-tree check does start the application in a real window on all three systems, which is evidence that it opens and its editor is reachable, not of the shell's behaviour.
- All figures are from one virtual machine with software rendering; they are not hardware results.

### Owner decisions {#ui-008-owner-decisions}

On 2026-12-11 the owner approved the checkpoint:

- **A, the frame: approved**, with the seven polish deviations fixed before NF-013 continues (wordmark; title-case tool window headings; green Run and red Debug with disabled and active states; file-type icons registered through language modules with generic fallbacks; tab separators and file-type icons; smaller, muted breadcrumbs; no Git branch item on the default status bar), through shared tokens, components and registries.
- **B, ADR 0062: accepted** as written. Phase 5 stays final polish, consistency and verification.
- **D, `muda`: approved for macOS only**, a target-specific dependency of the native application, on the command registry and key map, with availability, trust and permissions kept, no duplicate handlers, shortcut paths or state, and a licence, transitive-dependency, size and verification record.
- **Performance:** the ~5 MiB idle increase is accepted provisionally; NF-018 attributes it (objectives unchanged) and adds the notification-load benchmark. Review whether the project fingerprint can use an existing revision counter or typed invalidation instead, without a new abstraction.
- **Carried:** pending hardware, accessibility, input-method, security and correctness verification; the bidi wrapping defect before NF-026; run configurations after NF-018.


## Polish after UI-008 {#ui-008-polish}

The seven deviations the owner asked for, each through a shared token, component or registry rather than one view's styling, plus the approved macOS menu bar.

| Deviation | Change | Where |
|---|---|---|
| Wordmark | "Sorite" beside the mark (token `text.brand`); it is the first thing a narrow toolbar drops | `toolbar_ui.rs` |
| Title-case headings | The shared tool window header renders titles in title case | `components.rs` |
| Green Run, red Debug | `icons::Tone` (`Go`, `Debug`) on the shared action button, with disabled and active states; contrast pairs added to the token check | `icons.rs`, tokens |
| File-type icons | Language modules declare `LanguageIcon` (badge and tone, NF-R10 in the core); `model::file_icons` resolves a path to it with generic file and folder fallbacks | `file_icons.rs`, explorer rows |
| Tab separators and icons | Editor tabs draw the same file icon and a separator token | `EditorTab`, shell |
| Breadcrumbs | The small type tier, muted | `shell_ui.rs`, `labels.rs` |
| Git branch status item | Hidden by default (`status.sorite.status.vcs`), shown again from the status bar's context menu; the trust item cannot be hidden | `model::status` |

**Run commands.** The core's `run.run`, `run.debug`, `run.stop` and `run.rerun` (Phase 3 018, default keys from the core: Ctrl+F5, F5, Ctrl+F2, Ctrl+Shift+F5) replace the native app's own run commands. Until native run configurations arrive after NF-018, a command with no configuration selected falls back to the selected task target (the decision card's recommended option); the core's handler runs as soon as a configuration is selected.

**One menu structure.** `model::app_menu::structure()` is the only list of menu entries. The in-window application menu draws it, and `app_menu::bar()` resolves it for a native menu bar: titles from the command registry, enabled from each command's availability (workspace, trust), keys from the key map, and a key shown only where `keys::allowed` says the key would run that command in the current focus.

### Native macOS menu bar {#macos-menu-bar}

`apps/desktop/src/macos_menu.rs`, compiled on macOS only. Each frame it compares `app_menu::bar()` with what it last installed and rebuilds the `NSMenu` only when the entries, enabled states, checks or keys changed (for example when the focus moves into a text field). A pick becomes an `app_menu::Action` that `AxiomApp::apply_bar_action` carries out with the in-window menu's calls, so commands still pass the core's access check. It adds the platform entries the application menu expects: About, Services, Hide, Hide Others, Show All, and a Window menu (Minimize, Zoom, Full Screen); Exit appears as Quit Sorite.

- **No duplicate shortcuts.** A menu key equivalent takes the key before the window sees it; if a key still reaches the window and runs a command, a menu pick of the same command within 300 ms is dropped. Bare typing keys (Escape, Tab, arrows) never become key equivalents; function keys may.
- **System keys.** Hide (⌘H), Hide Others (⌥⌘H) and Minimize (⌘M) are added only when the key map leaves their keys free; by default ⌘H is Replace, so Hide has no menu entry. Quit gets ⌘Q unless the key map binds Exit or uses ⌘Q.
- **Dependency.** `muda` 0.22.2, a `cfg(target_os = "macos")` dependency of `apps/desktop` only, default features off. See [dependencies](../development/dependencies.md#native-frontend).
- **Verification.** The model and the accelerator mapping are tested on every system. The macOS code could not be linked here (no macOS SDK for `ring`'s C code), so it was type-checked against muda for `aarch64-apple-darwin` with stand-in types for the Sorite ones; CI's macOS jobs build the real app. Behaviour on a Mac is UV-6, open.
- **Binary size.** Not measured yet: compare the macOS dev build archives of the next push run with run `48736060424`.

## NF-018: Checkpoint B {#nf-018-checkpoint-b}

The native frontend queue's checkpoint B presents the unified frame with the views of NF-013 to NF-017 inside it. The full checkpoint is in the [native frontend ledger](./native-frontend-validation.md#nf-018-checkpoint-b-daily-editing). This section holds the unified-UI parts that the queue's amendment asks for.

### Measurements (U20)

The native workbench was measured against the UI-001 baseline rebuilt and run in the same session, with the conditions and the full table in [the ledger](./native-frontend-validation.md#measurements-by-scope).

- **Within the run-to-run spread:** key-to-pixels (p50 12.0 against 11.4 ms), `open50`, `scroll` and `multiselect`.
- **Above the baseline:**
  - start-up to the first frame, +20 to +35 ms;
  - opening the 10 MB and 1 MiB-line files, +11 and +13 ms;
  - typing in a split, +3 ms;
  - tab switching, +0.8 ms;
  - search, +4 ms;
  - idle memory, +16.5 MiB in this session. About 5 MiB of it is the label atlases (one text atlas per type size); a fix is proposed to the owner.

Three regressions this checkpoint found were fixed, each with a test: 10-caret typing, long-line typing, and typing below a long indented block. The rest is spread over drawing the unified UI under software rendering. The notification-load benchmark (deferred from UI-006) is in the same table.

### Beside the prototype

The dogfooding screenshots (`/mnt/project-files/unified-ui/nf018-*.png`) show the shell with the Search, Problems, Run, Terminal, Debugger and Notifications views that NF-015 to NF-017 built. `nf018-side-by-side-dock-dark.png` puts the prototype's dock (left) beside the application's Debugger dock (right).

Deliberate deviations stay as listed at [UI-008](#ui-008-checkpoint-the-unified-frame), with two additions:

- the bottom dock also has References and Output tabs, which are real views that the prototype does not show;
- the Debugger's header carries the prediction switches (NF-017).

### Inventory status

216 entries: **169 working, 19 partial, 28 missing**. At UI-008 there were 196 entries: 139 working, 26 partial, 31 missing.

- **New entries.** NF-013 to NF-017 and Phase 3 018 to 025 registered 20 new entries.
- **Corrected lines.** The Search, Problems, Terminal and Debugger lines (views and components) still described the egui application's views. They are corrected to working. The Run window stays partial, because its problem and test lists use toolkit labels.
- **References list.** It was not converted by NF-014. It is marked partial with that note.
- **Open lines.** Every open line names its package ([inventory](./unified-ui-inventory.md)).

### Older egui panels

- **Removed or replaced:**
  - the notice list (UI-006);
  - Explorer and Local History (NF-012, UI-007);
  - Search and Problems (NF-015);
  - Terminal and Run (NF-016);
  - the Debugger, converted, and the prediction panel, removed (NF-017).
- **Still present:**
  - references list and find bar (proposed for the next editor-adjacent package);
  - AI and agent views, review and request preview dialogs (NF-020);
  - Extensions dialog (NF-022);
  - Development Environment list (NF-023);
  - task editor (Phase 3 018);
  - prompt banners (NF-024).

### Interim report (U24)

- **Summary of UI changes since UI-008.** These views now sit in the unified shell:
  - the editor's gutter marks, guides, rainbow brackets, folding and find (NF-013);
  - Structure, breadcrumb symbols, lenses, hints and the editor context menu (NF-014);
  - Search and Problems (NF-015);
  - Terminal and the Run window (NF-016);
  - the Debugger with prediction (NF-017).

  The seven UI-008 polish items and the macOS menu bar are in place.
- **Features integrated.** 169 of 216 inventory entries.
- **Incomplete or unavailable.**
  - 19 partial and 28 missing, each with its package.
  - Run configurations are not native yet: they come next, by the owner's decision.
  - Version control views come in NF-019.
- **Architectural changes.** None beyond ADR 0062. Shared-crate changes came as NF-R10 to NF-R18, each landed by the core's owner.
- **Removed or consolidated.** See above.
- **Test results.** In the [ledger](./native-frontend-validation.md#nf-018-checkpoint-b-daily-editing).
- **Before and after measurements.** Above.
- **Remaining defects and follow-up:**
  - the label atlas memory (owner decision);
  - the remaining per-frame cost under software rendering;
  - the two egui lists;
  - UV-1 to UV-6;
  - the NF-002 wrapping defect (before NF-026).

## Native run configurations (U15) {#native-run-configurations}

Run configurations now follow U15 in the native workbench. Details and tests are in the [native frontend ledger](./native-frontend-validation.md#native-run-configurations).

- **Toolbar (U5).** The configuration selector lists configurations, favourites first, then **Edit Run Configurations…**. Run and Debug start the selected one, and a disabled button says why.
- **Dialog (U15).** The list on the left has add, copy, delete and favourite. The settings on the right show only the fields the type uses. Types come from the core and the language modules; the shell has nothing language-specific. Problems show as you type, and the dialog shows what Run and Debug start. Shared and private configurations are kept apart, and secrets go to their own private file.
- **Status bar (U17).** The run item shows the selected configuration and how many sessions run, and clicking it opens the selector.
- **Shared components only.** The dialog, setting rows, icon buttons, tree rows and focus ring; no new bespoke control.
- **Inventory.** 173 working, 18 partial, 25 missing, of 216.

## NF-026: Checkpoint C {#nf-026-checkpoint-c}

The native frontend queue's checkpoint C presents parity with the frozen WebView workbench on the unified shell. The full checkpoint is in the [native frontend ledger](./native-frontend-validation.md#nf-026-checkpoint-c). This section holds the unified-UI parts that the queue's amendment asks for.

### Measurements (U20)

Native, the UI-001 baseline and WebView were measured with the same kit, workloads and session on the virtual machine; the table and its reading are in [the native frontend ledger](native-frontend-validation.md#nf-026-checkpoint-c). In short: native regressions against the baseline grew since checkpoint B (scroll, tabs, opening 50 files, opening a large file, typing p95 and idle CPU) and are listed for investigation before NF-027. These are advisory virtual-machine numbers, not hardware results.

### Inventory status

244 entries: **214 working, 7 partial, 23 missing** (checkpoint B: 216 entries, 169, 19, 28).

- **Corrected here:** `view.localHistory` (reached as `view.toggleHistory`), the shell component `App` (UI-004 and UI-005 done) and `DeclarativeView` (as the WebView: trees drawn, other models unavailable).
- **Partial:** the Run window's lists and the task editor (drawn with toolkit labels or the egui application's own dialog), and four package commands whose results arrive as notifications until a Dependencies window exists.
- **Missing:** the native views of Phase 3 026 to 029 (Tests, coverage, Dependencies, package dialogs), which the WebView never had. Every open line names its package or waits for the owner's decision.
- **Planned features without a subsystem** (Power Save Mode, cache invalidation, indexing state, databases, close project, recent projects in the core) are unchanged.

### Older egui panels (U22 step 9)

Removed or converted since checkpoint B: the references list and find bar (NF-019), the AI and agent views and dialogs (NF-020), the Extensions dialog (EM-005, NF-022), the Development Environment list (NF-023) and the prompt banners (NF-024). Still present: the task editor dialog and the Run window's two lists. No duplicate entry point remains.

### Interim report (U24)

- **Summary of UI changes since checkpoint B.** Version control (NF-019), the AI window (NF-020), the Markdown preview in its own host (NF-021), contributed views, commands and status items (NF-022), the Settings dialog with appearance, icons and the development environment (NF-023), dialogs one at a time with safe defaults and a shared banner (NF-024), the Resources window (Phase 3 030), native run configurations, the Debugger additions and artifact listings.
- **Features integrated.** 214 of 244 inventory entries.
- **Incomplete or unavailable.** 7 partial and 23 missing (above); the preview and panels on Windows and macOS.
- **Architectural changes.** ADR 0084 (preview host, proposed). Shared-crate changes came as NF-R19 to NF-R23, each landed by the core's owner.
- **Removed or consolidated.** See above.
- **Test results.** In the [ledger](./native-frontend-validation.md#nf-026-checkpoint-c).
- **Before and after measurements.** Above.
- **Remaining defects and follow-up:** the 8 generated text lines; the Run window lists and task editor; popups inside the window; native views for Phase 3 026 to 029; the label atlas memory; UV-1 to UV-6; the pending verification rows.
