---
title: Native frontend acceptance trace
sidebar_label: Native frontend acceptance trace
---

# Native frontend acceptance trace

:::info[NF-029 closing trace]

This is the requirements-to-evidence trace that closes NF-029 (checkpoint D), presented for the owner's review. The native workbench is the default desktop IDE since 2026-12-17. By the owner's decision of that day ([ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md)), owner-run and physical-machine checks are **deferred, not waived**, to the final Phase 5 production qualification checkpoint ([FINAL-000](https://github.com/rowan-smith/Sorite/blob/claude/project-thread-yyz7ay/next-impl/phase-5-final/000-deferred-owner-hardware-verification.md)). Rows marked "deferred to FINAL-000" are met on automated CI evidence and still need that check. No row is cleared by VM or CI evidence where it needs a physical machine.

:::

**Revision.** The evidence below is pinned to the Phase 3 acceptance revision **6890acc9** on the Phase 3 branch: after the rename to Sorite and the history rewrite (2026-12-17), with the native work merged. Extended run [50169233574](https://github.com/rowan-smith/Sorite/actions/runs/50169233574) passed every test job on Linux, Windows and macOS, with the macOS and Windows real tools and the native workflows on both, and built all 8 dev builds (`sorite-native-experimental-<target>` and `sorite-web-experimental-<target>` for x86_64 Linux, x86_64 Windows, arm64 and x86_64 macOS). Attempt 1 failed in two jobs only: macOS Rust got no runner (infrastructure), and on Windows `the_version_control_tool_window_stages_and_commits` missed its context menu. That test races the "Refreshing the status" note, which moves the change rows between finding a row and clicking it (reproduced on Linux; the test fix follows after the review, and the moving note is logged as a UI finding). Attempt 2 reran those two jobs and passed. The earlier reconciled revision 18d34f33 (run [49898027119](https://github.com/rowan-smith/Sorite/actions/runs/49898027119)) and the runs named in rows below are history, not the acceptance evidence.

Each row names a requirement of [ADR 0044](../adr/0044-native-workbench-and-editor.md) or the [migration specification](./native-frontend-migration.md), where its evidence is, and its status:

- **Met (CI)**: implemented, with tests that pass on Linux, Windows and macOS CI runners. CI runners are virtual machines; this is engineering evidence, not hardware evidence.
- **Met (CI), hardware pending** or **deferred to FINAL-000**: as above, with a pending-verification row (PV-n) that must still pass on a physical machine at the end of Phase 5.
- **Limited**: implemented with a recorded limit the owner has accepted or deferred.
- **Open**: not met yet.

Evidence links point to sections of the [validation ledger](./native-frontend-validation.md).

## ADR 0044 decisions

| § | Requirement | Evidence | Status |
|---|---|---|---|
| 1 | One process: core, toolkit-free workbench model, editor view, thin toolkit layer; rich content in separate preview processes | [NF-001](./native-frontend-validation.md#nf-001-promote-the-view-and-model-crates), [NF-007](./native-frontend-validation.md#nf-007-workbench-model-views-docks-tabs-commands-menus-focus-core-events), [NF-021](./native-frontend-validation.md#nf-021-preview-host) | Met (CI) |
| 2 | egui first; model and view independent of the toolkit; no general-purpose GUI framework | Crate boundaries (`ide-workbench`, `ide-editor-view` have no egui dependency); lint `views_reach_files_only_through_the_core` | Met (CI) |
| 2 | Text that can hold user content is laid out by the editor view's layout, not egui's | [NF-011](./native-frontend-validation.md#nf-011-shell-rails-docks-tabs-splits-status-bar-palette-quick-open-menus); label cache bounded even without frames ([NF-027](./native-frontend-validation.md#nf-027)) | Met (CI), hardware pending (PV-1) |
| 2 | Repaint only on events; caret stops blinking after input | [NF-004](./native-frontend-validation.md#nf-004-rendering-presenters-renderer-choice-retained-surface-caret) | Met (CI), hardware pending (PV-4) |
| 3 | Two presenters (mesh, retained software surface); renderer chosen before the first window, automatic with override | [NF-004](./native-frontend-validation.md#nf-004-rendering-presenters-renderer-choice-retained-surface-caret), ADR 0045 | Met (CI), hardware pending (PV-4) |
| 4 | Core authoritative for text, undo, selections, persistence, trust; every edit one core transaction; no page-side replica | [NF-003](./native-frontend-validation.md#nf-003-the-native-application-uses-the-editor-view), [NF-013](./native-frontend-validation.md#nf-013-editor-features-and-multi-caret-correctness) | Met (CI) |
| 4 | The experiment's limits are production requirements | [Correctness table](#correctness-requirements) below | See below |
| 5.1 | Page content under an enforceable sandbox, verified before load; refused with a reason otherwise | Real-host tests on three systems ([NF-027](./native-frontend-validation.md#nf-027)) | Met (CI), hardware pending (PV-12) |
| 5.2 | Typed, versioned, bounded channel; strict content policy; navigation refused except the served page | `ide-preview-channel` limits and fuzzing; real-host tests | Met (CI) |
| 5.3 | Extension content keeps an enforceable boundary on every platform; containment never weakened | Linux: hostile-panel test passes. Windows and macOS: panels **refused** (WebRTC escapes); owner accepted as a deliberate limitation ([ADR 0084](../adr/0084-preview-host-arrangement-per-platform.md#owner-decision-2026-12-16)) | Limited; PV-13 open, containment scheduled with P4-036 |
| 5.4 | First-party preview in-process only where memory is returned; otherwise isolated | Isolated on all three systems; reclamation within 0.3 to 1.8 MiB of the start after closing (CI runners) | Met (CI), hardware pending (PV-12) |
| 5.5 | Created on show, ended when closed or hidden, never warm; crash or hang ends it with Reload | Window tests with a fake host ([NF-021](./native-frontend-validation.md#nf-021-preview-host)) | Met (CI) |
| 6 | Declarative contributions drawn natively; custom UI only in an isolated panel host; no in-process extension UI; confirmations first-party and undrawable by contributions | [NF-022](./native-frontend-validation.md#nf-022-extension-ui), [NF-024](./native-frontend-validation.md#nf-024-dialogs) | Met (CI) (panels as 5.3) |
| 7 | Views reach workspace services only through the core; no local-only path assumptions in model or views | [NF-008](./native-frontend-validation.md#nf-008-workspace-service-boundary-and-remote-readiness); lint and boundary tests | Met (CI) |
| 8 | Reuse: WebView pure models ported with their cases; pinned Wry reused by the preview host | Parity list; [NF-028 work](./native-frontend-validation.md#nf-028-work) | Met (CI) |
| Amendment | Both frontends kept, maintained, built, tested, with development artifacts; one core, no duplicated business logic | Extended run 49709857600 (both frontends, 5 targets); [NF-028 audit](./native-frontend-validation.md#nf-028-work) | Met (CI); NF-028 open |

## Correctness requirements

From the specification's [correctness table](./native-frontend-migration.md#correctness-requirements-carried-from-the-experiment).

| Area | Requirement | Evidence | Status |
|---|---|---|---|
| Shaping | Context across piece borders; direction controls carried; whole-line direction | [NF-002](./native-frontend-validation.md#nf-002-editor-view-text-correctness); 5000 generated seeds clean, the last four fixed in NF-027 | Met (CI), hardware pending (PV-1) |
| Labels | Labels with user text shaped by the editor's layout | [NF-011](./native-frontend-validation.md#nf-011-shell-rails-docks-tabs-splits-status-bar-palette-quick-open-menus) | Met (CI), hardware pending (PV-1) |
| Soft wrap | Continuous across borders; stable scroll position | [NF-002](./native-frontend-validation.md#nf-002-editor-view-text-correctness) | Met (CI) |
| Accessibility | Document-relative stable positions; rectangles on request; long lines in pieces; inlay mapping | [NF-005](./native-frontend-validation.md#nf-005-accessibility-foundation-and-document-relative-text) | Limited: off-screen rectangles and long-line reading are reassessed after real screen-reader evidence (owner, 2026-12-16); PV-5 open |
| Multi-caret | Core typing rules for every selection in one transaction; affinity survives undo, redo and external edits | [NF-013](./native-frontend-validation.md#nf-013-editor-features-and-multi-caret-correctness) | Met (CI) |
| Input | Real input methods on each platform | Injected-event tests only | Deferred to FINAL-000 (PV-6): injected events only until then |
| Terminal | Colours and attributes from the core's snapshot | [NF-016](./native-frontend-validation.md#nf-016-terminal-and-tasks) | Met (CI) |
| Comparison | Side by side with aligned scrolling, staging and editing | [NF-019](./native-frontend-validation.md#nf-019-version-control-views) | Met (CI). Compare with Saved and local history copies show the core's hunks in both frontends |
| Popups | A popup may leave the window where the platform allows | Deferred by the owner until screen-reader evidence | Deferred to FINAL-000, with the screen-reader sessions |

## Specification rules, security, accessibility, platforms, budgets

| Area | Requirement | Evidence | Status |
|---|---|---|---|
| Rules | WebView stays the production default until the owner approves the switch | README, architecture overview, ADR 0029 and 0044 amendments | Met |
| Rules | Nothing claimed without evidence; VM figures labelled | Ledger entry format; PV-7 internal versus external timing labels ([NF-027](./native-frontend-validation.md#nf-027)) | Met |
| Testing | No test weakened; WebView tests ported or justified | Parity list, test inventory | Met (CI) |
| Unified UI inventory | Every registered entry reachable in the native app | `unified-ui-inventory.json` and its page (317 working, 0 partial, 0 missing at 307afb0) | Partly verified (corrected after the independent review, AD-4). The states are **declared by hand**. `ui_inventory.rs` checks that every registered entry has a line, not that it works. Many entries have their own shell or UI tests, but no test runs every registered command in the native app |
| Real tools in the native app | Java, JS/TS and C/C++ through the native UI with their real tools (owner decision D3, 2026-12-16) | `acceptance_tests.rs` drives Rust, .NET, Python and a mixed workspace; `acceptance_tools_tests.rs` drives Java (Maven, jdtls), TypeScript (npm, typescript-language-server, Vitest, js-debug) and C++ (CMake, GoogleTest, clangd, lldb-dap): project opening, diagnostics, completion, build and tests, and debugging for TypeScript and C++ ([real tools](./native-frontend-validation.md#nf-real-tools)) | Met (CI, three systems): Linux in the debug-acceptance leg, macOS and Windows in the "Native workflows (os, manual)" jobs of run 50169233574 on 6890acc9 ([MV-3](./native-frontend-validation.md#nf-mv3)): every workflow passes on both, Windows Rust debugging included (lldb-dap 22.1.8). macOS C# debugging is a named Unsupported refusal (no arm64 netcoredbg). Java debugging keeps its approved deferral to P4-026 |
| Security | NF-025 review; S-4 and S-5 accepted residual risks | [NF-025](./native-frontend-validation.md#nf-025-security), [S-4/S-5](./native-frontend-validation.md#nf-026-s4-s5) | Met (CI); fuzzing on Windows and macOS pending (PV-15) |
| Security | Dead proxy is not a general boundary | ADR 0084 owner decision | Recorded |
| Accessibility | Every control named; the platform tree readable | Two different checks (corrected after the independent review, RC-3d). Every control having a role and a name is checked **in process**, on the AccessKit tree the app builds (`assert_every_control_named`), not on the platform tree. The platform tree check (`a11y_tree_check.py`: AT-SPI on Linux, UI Automation on Windows, AX on macOS, in CI) checks **only the editor's text node**: its name, its text, a line far outside the viewport, and one character's screen rectangle | Met (CI) as stated; no platform-tree check of other controls; real screen readers open (PV-5, PV-8 to PV-14) |
| Cross-platform | Linux X11 and Wayland, Windows x64, macOS arm64 and x64 build and test | Extended runs test on Linux x64, Windows x64 and macOS arm64. Dev builds for 4 targets per frontend | Met (CI) for those three. Deferred to FINAL-000: Wayland in a real session; the `x86_64-apple-darwin` build is cross-built on an arm64 runner and has never been run (MV-5: Intel Mac or Rosetta, to be recorded as which) |
| Budgets | Measured by scope with full conditions; advisory | [NF-026 performance](./native-frontend-validation.md#nf-026-perf), kit FORMAT 2 | VM figures only; hardware measurement open (PV-2, PV-7) |

## Register of uncertainties

From the specification's [register](./native-frontend-migration.md#register-of-uncertainties). Each entry is resolved, accepted by the owner, or handed to a named later package. FINAL-000 is the final Phase 5 production qualification checkpoint.

| Uncertainty | State now | Disposition |
|---|---|---|
| Hardware memory, latency, start-up, idle CPU | VM and CI figures only | FINAL-000 (kit M sessions); advisory figures earlier in P4H-003 |
| Initial renderer; software rendering at 4K; caret blink on hardware | Defaults chosen on VM evidence (ADR 0045) | P4H-016 rendering reassessment; hardware runs in FINAL-000 |
| Real input methods | Injected events only | FINAL-000 (kit I session) |
| Real screen readers; document-relative positions over a moving window | Tree checks in CI only | FINAL-000 (kit S session); popups and rectangles reassessed then |
| Complex text in labels | Resolved in NF-011 | Resolved |
| Preview embedding on Wayland; focus hand-over | Separate window built, not exercised in a real Wayland session | FINAL-000 (kit W10) |
| In-process control for extension content on macOS | Resolved: isolated host chosen; panels refused on macOS (WebRTC) | Containment with P4-036; PV-13 |
| In-process WebView memory on Windows and macOS | Resolved: isolated host on both, reclamation measured on CI runners | Hardware figures in FINAL-000 |
| HiDPI, mixed DPI, fractional scaling | Tests at scale factors; no real monitors | FINAL-000 (kit W1) |
| egui, Parley, AccessKit, winit churn | Versions pinned; upgrades recorded | Continues per release |
| CPU backend for egui at 0.0.2 | Not relied on | Resolved (not used) |
| Slint licence and capability | Not needed | Closed unless egui meets a stop condition |
| Architect design artefacts | Not in the repository | Phase 5 P5-001 |
| Remote workspace boundary and transport | Frontend side fixed in NF-008 | Phase 4 P4-039 |
| Foundational review decisions (events, registration, contracts) | Consumed through PF-004 to PF-011 | Resolved |
| Who runs the manual protocols, on which machines | Owner | Owner, in FINAL-000 |
| Terminal colours; multi-caret core rules | Resolved in NF-016 and NF-013 | Resolved |

## Bounds and hidden views (NF-029 preparation)

NF-029 asks that every queue, cache, job and buffer has a stated bound and overload behaviour, and that a hidden view builds nothing. This is a first pass over the native workbench (`apps/desktop`, `crates/ide-workbench`); the core's own bounds are in its ADRs.

**Hidden views.** `ViewSet` builds a tool window the first time it is shown. A change to a hidden view only sets one stale flag and counts it, then becomes one refresh when shown. `hidden_tool_windows_build_and_refresh_nothing` checks this for every tool window: show each, hide all, edit, save, add a file, resync, then assert no build or refresh. Debugger, Run, AI and preview have their own tests.

| What | Bound | Over the bound |
| --- | --- | --- |
| Editor line caches (folding ends, foldable lines, indents) | 4,096 lines each, emptied on each new revision | Emptied and rebuilt for the visible lines |
| Semantic line cache; tokens, hints, lenses, occurrences | 1,024 lines; 100,000 / 4,096 / 2,048 / 4,096 items | Cache emptied; extra items dropped |
| Highlight blocks (`doc.rs`) | 32 blocks per view | Emptied |
| Per-frame decorations (`Extras`) | Built each frame for the visible lines | Not kept |
| Label layouts and glyphs | The editor view's shared capacity, trimmed even without `begin_frame` | Oldest trimmed (regression test since 9b7d097) |
| File icons | 4,096 | Emptied |
| Notifications | 500 kept, 3 toasts, 2,000 bytes of text, 4 lines a row | Oldest dropped; text cut |
| Output window | 200 lines live; pages of the core's output, at most 4 a pull | Oldest dropped |
| Dialogs waiting | 4 | Refused |
| Focus history | 16 | Oldest dropped |
| Closed tabs, editor groups | 20, 8 | Oldest dropped; no new group |
| Comparison rows | 400,000 | Summarised |
| Change rows, repositories, commit message | 5,000, 64, 64 KiB | Cut with a notice |
| Extension panel hosts | 4 at once | Refused with a message |
| Dropped files; primary selection | 32; 1 MiB | Extra ignored; not copied |
| Per-tab state (views, comparisons, merges, previews, artifacts, history pages, terminal screens) | One per open tab or document | Dropped when the tab closes or the terminal ends |
| Hosted change-request reads | Queued per section; started as the core has room | Queue cleared on cancel or with no repository |
| Test tree index | Built per frame from the core's test registry (one entry per known test) | Bounded by the registry; runs shown 8, coverage files 200 |
| Run targets; settings extension list; list fields | 200; 256; 4,096 bytes | Cut |

Two kinds of entry still need wording before the final trace:

- Per-tab state is bounded only by the number of open tabs. Tabs have no limit today. Measured cost, `open50` and `open100` workloads (150-line Rust files), release build at 9a3e7aa, three runs each: PSS rises from 119 MiB to 148 MiB with 50 tabs and to 167 MiB with 100 tabs, about 0.5 MiB a tab. Opening stays at a median of 16 to 17 ms a file (p95 under 20 ms) at the 100th tab. These are VM figures (4 vCPU Xeon 2.30 GHz, 16 GiB, Xvfb 1280x800, glow software rendering), not hardware figures. **Owner decision (2026-12-16):** no fixed tab limit. Per-tab resource optimisation is deferred to Phase 4H P4H-007, which is extended to design a memory-budgeted, adaptive document and editor-view lifecycle (requirements in its amendment of 2026-12-16). These figures are its baseline. NF-029 adds no resource-management implementation. **Since P4H-007** the syntax trees have a limit and tabs out of sight are not drawn: [figures](./phase-4h-validation.md#p4h-007).
- The software presenter's test rasteriser keeps every texture. It is test-only and not in the product.

## Hand-over notes

These notes say what the native workbench gives each later package to start from, so that no evidence is gathered twice. 

**Phase 4H P4H-003, hardware benchmarks.** Start from the owner-run kit, not new scripts. `tools/native-frontend/kit.py` writes FORMAT 2 result files (format 3 since P4H-003): every timed figure says whether it is `internal` (a clock in the app) or `external` (`xready`, `xlatency`, X11 only). It records the display, scale, refresh rate, renderer, build digest and machine kind with each figure. `kit.py check` refuses a file without them. `slow_start.py` (M4) covers a slow session start. All figures so far are VM or CI runner figures. None of them is hardware evidence.

**P4H-004, start-up and readiness.** The core's `StartupTracker` already splits the start into stages (session, project, first frame, tabs, interactive) and `--perf-startup` prints them. Keep the 250 ms splash rule and add no artificial delay (owner decision, Phase 3 038). Record cold and warm starts apart, with their exact conditions. Preview processes start on demand and are never kept warm (owner decision on ADR 0084). Semantic readiness is not measured yet. The reopened-tab queue (startup waits on the core's read budget, never refused as busy) is where a large session's start-up cost sits.

**P4H-016, rendering reassessment.** ADR 0045 picked the defaults on VM evidence: glow on Linux, wgpu on Windows and macOS, a software fallback, and the mesh presenter. The kit's M2 and M3 runs give one file per renderer for each machine. Software rendering at 4K and caret blink cost on hardware are open entries in the register above.

**Phase 5 P5-002, design tokens.** Views use tokens only. The lint `views_use_tokens_only` refuses a numeric size in view code unless it says why it is not a size. Colours, spacing and sizes come from `style::tokens`, filled from the core's appearance contract. A new token set is therefore a change of the token tables and themes, not of the views.

**P5-003, visual regression.** The native suite renders through egui_kittest. `components_tests.rs` already keeps scene snapshots of the component gallery in both themes at 100 and 200 per cent. The screenshots in `/unified-ui/` were taken on Xvfb with software rendering. They show layout, not colour accuracy or sharpness on a real display. A visual regression suite can start from the gallery's snapshot harness.

## NF-029 closed

NF-029 closes on this trace (owner decision 2026-12-17: close packages whose only remaining blockers were deferred manual or hardware checks). Its remaining hardware items move to [FINAL-000](https://github.com/rowan-smith/Sorite/blob/claude/project-thread-yyz7ay/next-impl/phase-5-final/000-deferred-owner-hardware-verification.md):

- **Owner-run kit:** run it, fix what it finds, and update the rows above; VM and CI evidence never clears a pending row.
- **Measurements:** final measurements by scope on hardware, and a proposal for steady-state budgets (advisory; P4H-003 may take advisory figures earlier).

The hand-over notes above are final.
