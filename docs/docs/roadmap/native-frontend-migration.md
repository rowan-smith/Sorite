---
title: Native frontend migration specification
---

# Native frontend migration specification

Status: **proposed**, prepared for owner approval on 2026-12-10 together with the proposed [ADR 0044](../adr/0044-native-workbench-and-editor.md). No migration work has started. The WebView workbench is the default frontend and [ADR 0029](../adr/0029-frontend-roles-after-phase-2-5h.md) is in force until the owner accepts 0044.

This page says how the product would move from the WebView workbench to a native workbench and editor with WebViews on demand: what must exist at the end, in which order it is built, how it is checked, and how the rest of the roadmap changes. The architecture itself is in the ADR and is not repeated here.

## Owner decision this follows

At Gate 2 the owner decided that the [feasibility evidence](./frontend-feasibility-stage-c.md) is sufficient for architectural selection and migration planning, that physical-hardware benchmarking (Stage A) is deferred into implementation and hardening, and that hardware performance and accessibility verification remain mandatory production acceptance criteria. No further stand-alone feasibility experiment is planned.

## Rules for the whole migration

1. The shared core and the authoritative document are kept. No package moves durable state into the frontend.
2. Reuse before writing: the egui application, the experiment's view and model crates, the WebView frontend's pure models and tests, the pinned Wry and its sandbox settings.
3. No general-purpose toolkit. A package may add a widget the workbench needs; it may not add layout engines, styling systems or widget sets for their own sake. Anything that looks like one stops and goes to the owner.
4. The WebView workbench stays the default, buildable and tested until the owner switches the default at the parity checkpoint. It receives fixes, not features, once the native shell exists.
5. Nothing is claimed without evidence. Virtual-machine figures are labelled as such and never stand in for hardware.
6. Views reach workspace services only through the core's interfaces and events, so that a remote workspace stays possible (ADR 0044, section 7).
7. Checkpoints stop for the owner. The fallback at every checkpoint is to stay on the WebView workbench.

## Target structure

```mermaid
flowchart TB
  app[apps/desktop: native application, egui views, windowing]
  wb[ide-workbench: toolkit-free model of views, docks, tabs, commands, menus, focus]
  ev[ide-editor-view: layout, scene, input, accessibility window, retained surface]
  core[ide-core and the crates below it]
  ph[preview-host: separate process, Wry, sandbox]
  app --> wb --> core
  app --> ev --> core
  app -. typed channel .-> ph
```

| Piece | Comes from | Notes |
|---|---|---|
| `ide-editor-view` | `experiments/native-frontend/editor-view` | Depends on no toolkit and not on `ide-core`; reads through `Source` |
| `ide-workbench` | `experiments/native-frontend/core-bridge` (session, workbench, tree models) and the WebView frontend's pure models | Depends on `ide-core`; no toolkit |
| Native application | `apps/desktop` | Its editor widget is replaced by the editor view; views are added per package |
| Preview host | `experiments/native-frontend/webview-lab` and `apps/desktop-web/vendor/wry` | Own binary; never loaded into the main process on Linux |

Crate names are proposals; the first package fixes them.

## Feature parity

Parity means: every capability the WebView workbench has at the freeze point (below) is present in the native application, or is listed as an accepted gap by the owner. The checklist is by area, with the existing implementation that defines the behaviour.

| Area | Defined today by | Reuse |
|---|---|---|
| Shell: rails, three docks, move, reorder, hide, reset, distraction-free, layout per workspace | `dock.ts`, ADR 0040, `WorkbenchLayout` | Model ported; storage unchanged |
| Tabs: pin, drag, reopen closed, splits | `tabsModel.ts`, `split.ts` | Model ported; splits are two views over one document |
| Commands, palette, key bindings, menus, context menus | `commandModel.ts`, `keys.ts`, ADR 0033 | One command path kept; menus native on macOS |
| Quick open, symbols, find in files, replace | `QuickOpen.tsx`, `SearchView.tsx`, core search | Core unchanged |
| Explorer, multi-root, file operations with undo, local history | `Explorer.tsx`, `HistoryPanel.tsx` | Core unchanged |
| Editing: typing rules, multi-caret, find and replace, folding, guides, rainbow brackets, sticky scroll, snippets, templates | `src/editor/*`, typing vectors | 924 typing vectors already pass through the view |
| Language features: diagnostics, completion, hover, signature help, inlay hints, semantic tokens, code lenses, outline, breadcrumbs, navigation, hierarchies, code actions, reviewed edits, formatting | `semantics.ts`, `Outline.tsx`, `Review.tsx`, `Locations.tsx` | Core `semantics` unchanged |
| Supporting files: schemas, structured outline, Markdown links and preview | `MarkdownPreview.tsx`, core `supporting` | Preview moves to the preview host |
| Problems, inspections | `Problems.tsx`, `problemsModel.ts` | Model ported |
| Tasks, task editor, terminal | `TasksPanel.tsx`, `TaskEditor.tsx`, `TerminalPanel.tsx` | Terminal drawn by the editor view; needs colours in the core's snapshot |
| Debugger and prediction | `DebugPanel.tsx`, `debugView.ts` | egui `debug_ui.rs` and `prediction_ui.rs` exist |
| Version control: status, gutter, diff, staging, operations, history, annotations, merge, submodules, worktrees | `vcs*.ts`, `DiffView.tsx`, `MergePane.tsx`, `VcsHistory.tsx`, `VcsOperations.tsx` | Models ported; core unchanged |
| AI: chat, preview, inline suggestions, agent runs and approvals | `AiPanel.tsx`, `AiPreview.tsx`, `inline.ts` | egui `ai_ui.rs` and `agent_ui.rs` exist |
| Extensions list and contributions | `Extensions.tsx` | Declarative rendering |
| Appearance: themes, tokens, decorations | `theme.ts`, `decorations.ts`, core appearance | Tokens become data for the native views |
| Dialogs, trust, external changes, recovery | Tauri host dialogs, core | First-party dialogs; rules unchanged |
| Diagnostics for developers: self-test, compatibility report, performance workloads | `src/perf/*`, scripts | Workloads re-pointed at the native binary |

**Freeze point.** The WebView feature set is frozen for parity at the Phase 3 checkpoint after package 013E. User-interface work that Phase 3 adds after that point is built once, natively (see reconciliation).

Not carried over, because the thing they serve is gone: the document replica and its reconciliation, the bridge command contract in the page, bridge fuzzing, editor view parking (the native view is cheap to keep), the WebView renderer policy for the main window.

## Packages and sequence

Identifiers are `NF-nnn`. Each package follows the existing worker protocol: smallest working slice, tests, canonical documentation, evidence in a ledger (`native-frontend-validation.md`, created by NF-001), task file deleted with the commit. The queue files are created only after the owner approves this specification.

```mermaid
flowchart LR
  A[Foundation NF-001 to 008] --> CA{Checkpoint A}
  CA --> B[Shell and editing NF-010 to 016] --> CB{Checkpoint B}
  CB --> C[Remaining views NF-020 to 026] --> CC{Checkpoint C: parity}
  CC --> D[Switch and retire NF-030 to 032] --> CD{Checkpoint D}
```

### Foundation

| Package | Work | Depends on | Done when |
|---|---|---|---|
| NF-001 | Promote the experiment's view and model crates into the product workspace with their tests; queue, ledger, CI tiers and test selection; dependency review entries (Parley, swash, AccessKit, softbuffer, unicode-bidi) | ADR accepted | Workspace builds and tests on three systems in CI; nothing else changes |
| NF-002 | Editor view hardening: interface review, fuzzing with hostile text and long lines, shaping with context for joined runs longer than the border window, inlay-aware accessibility positions | NF-001 | Fuzz targets run in the extended tier; the two Stage C gaps are closed or listed |
| NF-003 | The native application uses the editor view in place of the egui editor widget | NF-001 | Typing vectors, the property test and the egui application's existing UI tests pass; old widget removed |
| NF-004 | Rendering: one presenter interface with the mesh path and the retained surface; renderer choice before the first window with an override; software path evaluated (system software OpenGL or WARP, and the third-party CPU backend); caret composition | NF-003 | Each path draws the same scene within a tolerance in tests; the choice and its measurements are recorded |
| NF-005 | Accessibility foundation: one AccessKit tree for workbench and editor, the caret-following text window plus whole text for small files, platform tree checks in CI (AT-SPI, UI Automation, macOS) | NF-003 | Automated tree checks pass on three systems; manual screen-reader protocol written |
| NF-006 | Input: input-method wiring and caret rectangle on three systems, key map model ported from `keys.ts`, clipboard formats, drag and drop of files | NF-003 | Automated injected-event tests pass; manual input-method protocol written |
| NF-007 | Workbench model: view registry, docks, tabs and groups, command path, menus, popups, focus, typed change events from the core in place of polling | NF-001 | Model tests pass without a window; the WebView models' test cases are ported |
| NF-008 | Test and measurement harness: UI tests without a display (kittest), scene snapshots, real-window checks, the external start-up and latency tools on three systems, the hardware kit | NF-003 | A change that breaks a view fails a test; the hardware kit runs on a developer machine |

**Checkpoint A.** Review, three-system CI, first measurements on physical hardware of memory, start-up, latency and idle CPU for the editor in the native application, first runs of the screen-reader and input-method protocols, and the decisions that depend on them: caret blink default, GPU or retained editor surface, software path. This is where Stage A happens for the first time.

### Shell and everyday editing

| Package | Work | Depends on |
|---|---|---|
| NF-010 | Shell: rails, docks, splitters, tabs, splits, status bar, palette, quick open, context menus, native menu bar on macOS, layout persistence | NF-007 |
| NF-011 | Explorer, multi-root, file operations, local history | NF-010 |
| NF-012 | Editor features: find and replace, folding, guides, rainbow brackets, sticky scroll, snippets, templates, format on save | NF-003 |
| NF-013 | Language features in the editor: diagnostics, completion, hover, signature help, inlay hints, semantic tokens, code lenses, outline and breadcrumbs, navigation, hierarchies, code actions, reviewed edits | NF-012 |
| NF-014 | Search view, replace, problems, inspections, workspace symbols | NF-010 |
| NF-015 | Terminal with colours and attributes (core snapshot change), tasks panel, task editor | NF-010 |
| NF-016 | Debugger, breakpoints in the editor, prediction | NF-012 |

**Checkpoint B.** The native application is usable for daily editing of the supported languages. Review, CI, measurements against the WebView workbench with the same workloads, updated parity table.

### Remaining views

| Package | Work | Depends on |
|---|---|---|
| NF-020 | Version control: status, gutter, side-by-side diff with staging, operations, history, annotations, merge | NF-012 |
| NF-021 | AI panel, preview, inline suggestions, agent approvals through first-party dialogs | NF-010 |
| NF-022 | Preview host: separate process, typed channel, scheme handler, per-platform arrangement; Markdown preview; reclamation measured on each system | NF-010 |
| NF-023 | Extensions view; native rendering of declarative contributions; web panels through the preview host | NF-022 |
| NF-024 | Appearance: theme tokens as data, decorations, settings, supporting-file features | NF-010 |
| NF-025 | Dialogs, trust, external changes, recovery, unattended mode, crash handling | NF-010 |
| NF-026 | Security review of the native application and the preview channel; fuzzing of the channel; dependency audit | NF-022 |

**Checkpoint C: parity.** Full parity table with evidence; extended CI on three systems; **physical-hardware performance results on each supported system; verification with real screen readers and real input methods on each supported system**; security review; experimental builds of both frontends from the same commit. The owner decides whether the native application becomes the default. If any mandatory criterion is unmet, the default does not change.

### Switch and retire

| Package | Work |
|---|---|
| NF-030 | Default switch: documentation, build instructions, development builds, ADR status changes |
| NF-031 | The WebView workbench: frozen fallback for a stated period or removed, by owner decision. The session host's command and event types are kept as the workspace-facing contract |
| NF-032 | Hardening pass on the native application from the findings of checkpoints A to C |

**Checkpoint D.** End of the migration.

### Size

An **estimate**, unchanged from the Stage C ledger: two to three and a half times the effort of the WebView migration and its hardening, with platform integration the least certain part. Reuse of the egui application lowers the foundation and some views (debugger, AI, tasks, explorer); it does not lower platform integration or testing.

## Testing

| Layer | What | Where it runs |
|---|---|---|
| Model | Workbench model and view logic without a window | Fast tier, every push |
| Editor view | Typing vectors, property tests against the core, layout tests for long lines and bidirectional text, retained-surface tests | Fast tier |
| UI without a display | Views driven through the toolkit's test harness, including injected input-method events and the accessibility tree | Fast or integration tier |
| Scene snapshots | Scenes and rendered pictures compared with a tolerance, in both themes | Integration tier |
| Real window | Scripted window checks on Linux, Windows and macOS, as today | Deep tier |
| Platform accessibility tree | AT-SPI, UI Automation and macOS accessibility read by a script | Deep tier |
| Fuzzing | Hostile text into the view; the preview channel | Extended tier |
| Acceptance scenarios | The existing per-language scenarios with real toolchains | Extended tier |
| Manual protocols | Screen readers (NVDA, Narrator, VoiceOver, Orca), input methods (Japanese, Chinese, Korean; dead keys; emoji picker), HiDPI and mixed-DPI monitors | Checkpoints A and C, by people, recorded in the ledger |

No test is weakened to pass, and no benchmark figure gates CI. Tests ported from the WebView frontend keep their cases; a case that no longer applies is removed with a stated reason.

## Security

The assessment is in the [Stage C ledger](./frontend-feasibility-stage-c.md#c5-security-assessment-of-the-hybrid). Requirements for the migration:

- Workspace trust, sharing rules and approvals stay in the core; the native application adds no path around them.
- Confirmations are first-party modal dialogs: worded by the code that asks, Cancel by default, one at a time, refused in unattended runs, never drawable by a contribution or a preview.
- Preview hosts run the web process sandbox, a strict content policy and a navigation handler that refuses everything but the served content; they receive no core access beyond the typed channel, which has size and rate limits and ends the host on violation.
- Untrusted text is shaped in the main process: the view is fuzzed, fonts are never loaded from a workspace, and the `unsafe` in the text stack is reviewed in NF-026.
- Native dependencies are tracked by `cargo deny` and advisories; the project owns their updates.
- No in-process extension code or extension drawing.

## Accessibility

Mandatory for production, verified at checkpoints A and C on every supported platform:

- Every workbench control is reachable by keyboard and present in the platform accessibility tree with a role and a name.
- Editor text can be read, navigated and selected by a screen reader through the whole document, with the caret and selection reported.
- Focus is visible and its order is predictable; a menu or dialog traps focus until closed.
- Contrast and non-colour cues meet the existing rules for both themes.
- If a moving text window proves unacceptable to a screen reader on a platform, that platform gets a text provider backed by the document (ADR 0044; Stage C9, option 3) before the default switches there.

## Cross-platform

Linux (X11 and Wayland), Windows and macOS are equal targets from NF-001: every package builds and tests on all three in CI. Platform-specific code is limited to windowing glue, the preview host arrangement, native menus and dialogs, and is listed per package.

## Performance budgets and regression criteria

Budgets are for the **complete native workbench on physical hardware**, one window, one small file open unless stated. They are the specification's objectives carried forward; the stretch figures stay as stretch.

| Measure | Budget | Stretch |
|---|---|---|
| Idle memory, whole process tree | 150 MiB | 130 MiB |
| Memory per additional open, unfocused document | 0.8 MiB plus the core's share | 0.5 MiB |
| Warm start until text is shown | 300 ms | 250 ms |
| Key to pixels, 900 K file, p95, measured outside the application | 16.7 ms | 8 ms |
| Key to pixels, 100,000-character line, p95 | 25 ms | 16.7 ms |
| Tab switch over 50 documents, p95 | 25 ms | 16.7 ms |
| Idle CPU, focused, caret blinking allowed | 0.05 s per 10 s | 0.02 s |
| Idle CPU, unfocused | 0 | 0 |
| Memory returned 30 s after closing a preview | within 15 MiB of the level before | |
| Terminal flood | no slower than the WebView workbench on the same machine | |

Regression criteria:

- **Against the WebView workbench**, on the same machine with the same external tools: the native application must be better on idle memory and key-to-pixels latency and no worse on start-up, tab switching and idle CPU. If it is not, the default does not switch.
- **Against itself:** every checkpoint repeats the workload matrix and compares with the previous checkpoint. A regression beyond noise is explained or fixed before the checkpoint closes.
- Figures are advisory in CI and decisive only at checkpoints, as the engineering rules require.

## Stop conditions

Work stops and returns to the owner, with staying on the WebView workbench as the default outcome, if:

- real input-method composition or screen-reader reading cannot be made correct on a supported platform with the chosen stack;
- at checkpoint A, the native editor on physical hardware misses the memory budget or does not beat the WebView workbench's latency, for a reason inherent to the toolkit or renderer;
- the preview cannot be embedded acceptably on a supported platform and a separate preview window is not acceptable;
- the toolkit blocks a required capability and the only way forward is a toolkit of our own;
- the effort, re-estimated at a checkpoint, exceeds what the owner will spend.

Meeting a toolkit stop condition first triggers a review of the named alternative (Slint), which needs its licence and capability questions answered before any code.

## Register of uncertainties

| Uncertainty | Kind | Resolved by |
|---|---|---|
| Memory, latency, start-up and idle CPU on physical hardware and real GPU drivers | Hardware | Checkpoint A, repeated at C (deferred Stage A) |
| Software-rendering cost at 4K and high refresh rates | Hardware | NF-004, checkpoint A |
| Caret blink cost in egui on hardware | Hardware | Checkpoint A |
| Real input methods on Windows, macOS, X11 and Wayland | Input | NF-006, checkpoints A and C |
| Real screen readers; whether a moving text window is acceptable | Accessibility | NF-005, checkpoints A and C |
| Complex text in workbench labels drawn outside egui's text engine | Platform | NF-010 |
| Preview embedding on Wayland; focus hand-over between workbench and preview | Platform | NF-022 |
| Memory kept by an in-process WebView on Windows and macOS | Platform | NF-022 |
| HiDPI, mixed-DPI monitors, fractional scaling | Platform | NF-008, checkpoint A |
| egui release churn and direction; Parley before 1.0; AccessKit and winit changes | Maintenance | Tracked per release; reviewed at each checkpoint |
| The third-party CPU backend for egui is at 0.0.2 | Maintenance | NF-004; not relied on |
| Slint's licence against AGPL and relicensing; Slint custom text accessibility and input | Licensing, capability | Only if the alternative is needed; owner and legal first |
| The Architect design system's artefacts are not in the repository | Design | Phase 5 package 001; needed before NF-024 fixes token names |
| Remote workspaces: where exactly the service boundary sits | Architecture | Phase 4 package 039, constrained by ADR 0044 section 7 |
| Colours in the core's terminal snapshot; core typing rules for several carets | Core | NF-015; backlog candidate |

## Reconciliation with the roadmap

The principle from ADR 0029 is kept: user interface is built once. The proposal is to migrate before the user-interface-heavy remainder of Phase 3, not after it.

| Roadmap item | Change proposed |
|---|---|
| Phase 3, packages 013 and 013A to 013E (in progress) | Continue unchanged on the WebView workbench to the 013E checkpoint. That checkpoint is the parity freeze point |
| Foundation NF-001 to NF-008 | May start on acceptance of the ADR, alongside Phase 3 to 013E: it touches new crates and `apps/desktop` only |
| Phase 3, packages 014 to 017 (languages) | Continue alongside the migration. They are mostly core and language crates; their small user-interface parts are built natively once the shell exists (after NF-010), or wait for it |
| Phase 3, packages 018 to 034 (run and debug configurations, advanced debugging, artefact inspection, decompilers, test explorer, coverage, dependencies, resource monitor, profiling, documentation) | Core, contracts and tests may proceed; **their views are built natively, after checkpoint B**. No new WebView views. Package 034's rendered documentation uses the preview host |
| Phase 3, package 035 (desktop maturity, welcome) and 038 (distribution, splash) | After checkpoint C, natively. The frontend decision the specification required "before 035" is this ADR |
| Phase 3, packages 036, 037, 039 | Unchanged in content; user interface natively |
| Phase 3 checkpoints (018, 025, 030, 035, 036, 039) | Kept. Checkpoints A to D of the migration are added between them where they fall |
| Phase 4 | Unchanged in content; all views natively. P4-023 (advanced editor capabilities) builds on the editor view. P4-035 (extension API maturity) and P4-036 (executable extension runtime evaluation) take ADR 0044 section 6 as a constraint. P4-039 (remote development assessment) takes section 7. P4-042 (cross-platform validation) repeats the manual protocols |
| Phase 4H | P4H-003 (native hardware benchmarks) repeats the checkpoint C measurements on the then-current build. P4H-005 (binary IPC for large documents), P4H-007 (adaptive editor view lifecycle) and P4H-008 (WebView idle overhead) lose their subject for the main window and are re-scoped to the preview host or dropped, by owner decision at the Phase 4H start. P4H-016 (rendering reassessment) becomes a confirmation of ADR 0044 against Phase 4H measurements |
| Phase 5 (Architect design system) | Applied to the native workbench only. P5-002 (tokens, themes, components) defines tokens as data consumed by native views; P5-003 (visual regression) uses the scene and picture snapshots of NF-008; P5-017 and P5-018 repeat the accessibility and performance verification. Phase 5 does not start before checkpoint C |
| Phase 2.5 package 014 (integration hand-over, egui retirement) | Obsolete if ADR 0044 is accepted: egui is not retired. To be closed by owner decision, not silently |
| ADRs | 0029 superseded in part and 0040 amended on acceptance of 0044; 0027 and 0028 become history for the main window and remain the basis of the preview host |

What this ordering costs: Phase 3 views wait for the native shell, so visible Phase 3 progress slows during the foundation and shell stages. What it saves: every view after 013E is built once.

An alternative order, finishing Phase 3 on the WebView first, is possible and is the owner's choice; it roughly doubles the user-interface work of packages 018 to 037.

## Decisions asked of the owner

1. Accept, amend or reject ADR 0044, including egui as the toolkit and Slint as the named alternative.
2. Approve this sequence, in particular migrating before Phase 3 packages 018 onwards, and the 013E freeze point.
3. Whether the foundation packages may start alongside Phase 3 before 013E.
4. Who performs the manual screen-reader and input-method protocols, and on which machines, at checkpoints A and C.
5. Whether a separate preview window is acceptable on Wayland if embedding proves impractical.
6. The fate of Phase 2.5 package 014.
