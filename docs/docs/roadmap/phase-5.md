---
title: Phase 5 — Architect UI and UX maturity
---

# Sorite — Phase 5: Architect

:::info[Standing owner decisions (2026-12-17)]

Recorded in [ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md).

**Verification policy.** No intermediate phase is gated on owner-run, manual hardware or physical-machine verification. Those checks (hardware performance, manual accessibility and screen readers, input methods, GPU, scaling, HiDPI and multi-monitor, physical install and launch, manual OS integration, the owner-run kit) are deferred, not waived, to the final Phase 5 production qualification checkpoint (FINAL-000). Automated correctness, security, integration and applicable CI verification stay mandatory and are not weakened.

**Frontend roles.** The native frontend is the default desktop IDE. The WebView frontend is the foundation for the future browser and cloud IDE (its desktop host is not assumed cloud-ready). Both stay maintained, buildable and tested on the same shared core and contracts. No public release is authorised.

:::

Status: planned. Requested by the owner on 2026-12-09; nothing on this page is implemented. Phase 5 starts after the owner accepts [Phase 4E](./phase-4e.md) (first-party extensions, which follows [Phase 4H](./phase-4h.md); amendment 2026-12-19). The work queue is `/next-impl/phase-5/`.

## Objective

Refine Sorite into a cohesive, professional IDE following the Architect design direction, while preserving functionality, security, accessibility and the Phase 4H resource budgets. This is a UI and UX maturity phase, not a frontend rewrite.

:::info[Amended 2026-12-11: Phase 5 is the polish phase]

The owner supplied a design reference and asked for the interface to be built as we go. The plan is on [Unified UI integration](./unified-ui.md): tokens, components, shell and toolbar are built first (UI-001 to UI-008), every later view package builds on them, and Phase 5 verifies, finishes and polishes what is left. That page **replaces the Architect values below** (colours, sizes, rail contents, settings grouping), and the frontend is the native workbench of ADR 0044. The package list and checkpoints are unchanged; each package's amendment says what was delivered earlier.

:::

:::warning[Design reference needed (superseded)]

The specification refers to the agreed Architect V3 to V3.6 design direction. No mock-ups or prototype were in the repository when this plan was written. Package P5-001 needs them, or the owner's confirmation that the specification text is the whole reference.

:::

## Summary of the Architect specification

- **Visual identity.** Sorite branding, the accumulation logo and "Intelligence by design". A compact blue-graphite look with subtle borders and restrained accents. Architect Dark and Light themes; existing themes keep working. Shared design tokens and components. Dark reference colours: background `#181e27`, panels `#151b23`, editor `#1b222c`, raised `#222c38`, borders `#303b49`, text `#d5deeb`, muted `#8796aa`, accent `#79aafa`, selection `#293e57`. Reference sizes: 44 px toolbar, 41 px rails, 38 px panel headers, 35 px editor tabs, 27 px status bar, adapted for scaling and accessibility.
- **Workbench.** Top toolbar: logo, hamburger, branch selector, global search, run configuration, Run, Debug, settings cog. Hamburger: File, Open, Recent Projects, Close, Invalidate Caches, Exit. Left rail: Project, Search, Git, Tests; Debug above Terminal at the bottom. Right rail: AI Assistant, Databases, Structure, Dependencies, Resources. Clicking an active icon hides its panel without ending its session.
- **Project explorer.** Project View by default from the shared project model, All Files, Open Files, Follow Active File, per-view persistence, lazy trees, no footer.
- **Database explorer.** A tree of data sources with lazy metadata, connection-bound consoles and bounded results in the bottom dock; only approved backend capabilities, nothing simulated.
- **Bottom dock.** Terminal, Debug, Problems, Output, Tests and Data. The debugger lives here with a predictive section that separates observed, static and speculative results.
- **Settings hub.** One searchable popup: Preferences, Personalisation, Development, System; deep links, live theme preview, real persistence.
- **Polish.** Editor chrome and popups, tool views, splash, welcome, recent projects, session restore, and a single-row status bar with Trusted and Index Ready on the left.
- **Engineering.** Reuse existing services and commands; no mock data; keep revisions, undo, trust, credentials and recovery; keyboard, screen reader, contrast, IME and scaling; functional and visual regression tests; before and after resource comparisons.

## Requirements and where they are planned

| Spec section | Requirement area | Packages |
|---|---|---|
| 1, 10 | Reconciliation and the Architect reference | P5-001, P5-020 |
| 2 | Visual identity, tokens, themes, components | P5-002 |
| 9 | Functional and visual regression tests | P5-003 |
| 3 | Toolbar, hamburger, rails, tool windows, layout | P5-004, P5-005 |
| 4 | Project explorer | P5-006 |
| 5 | Database explorer (depends on database approval) | P5-011 |
| 6 | Bottom dock and debugging | P5-007, P5-008 |
| 7 | Unified settings hub | P5-009, P5-010 |
| 8 | Editor and application polish, status bar, welcome | P5-012, P5-013, P5-015 |
| 9 | Accessibility, platform consistency, resource budgets | P5-014, P5-016, P5-017, P5-018 |
| Owner brief, section 9 | Dogfooding and experimental artefacts | P5-019 |

:::info Appearance packs (ADR 0065, accepted 2026-12-11)
P5-002 completes the first-party icon family and high contrast, P5-003 provides visual regression before P5-010 adds the Appearance page and the importer. See the [appearance packs plan](./appearance-packs.md) for the order of work.
:::

## Packages

| Package | Title | Priority | Outcome |
|---|---|---|---|
| P5-001 | Reconciliation, UX audit and the Architect reference | P0 | Reconcile the Architect specification with the workbench as it exists after Phase 4H, audit the current UI, and write the single Architect reference that every later package implements. |
| P5-002 | Design tokens, Architect themes and shared components | P0 | Implement the Architect design tokens, the Architect Dark and Light themes and a shared component set, and move existing views onto them. |
| P5-003 | Visual and functional UI regression infrastructure | P0 | Add screenshot-based visual regression tests and workflow tests so later packages cannot silently break appearance or behaviour. |
| P5-004 | Top toolbar and application menu | P1 | Build the Architect top toolbar and hamburger menu on the existing command infrastructure. |
| P5-005 | Navigation rails, tool windows and layout persistence **(checkpoint)** | P1 | Arrange tool windows on the Architect rails with consistent show, hide, resize, maximise and persistence behaviour. |
| P5-006 | Project explorer: Project View, All Files and Open Files | P1 | Make the explorer project-aware by default, with honest fallbacks and independent, persistent views. |
| P5-007 | Bottom dock and debugger presentation | P1 | Move debugging into the shared bottom dock with a consistent session layout and a dedicated predictive section. |
| P5-008 | Terminal, Problems, Output, Tests and profiling presentation | P1 | Polish the remaining bottom-dock tools with consistent controls and real execution state. |
| P5-009 | Unified Settings and Customisation hub | P1 | Provide one searchable settings popup opened from the cog, replacing scattered settings, theme and extension surfaces. |
| P5-010 | Languages and SDKs, extensions, themes and run configuration sections | P1 | Integrate toolchain, extension, theme and run-configuration management into the hub using the existing services and permission flows. |
| P5-011 | Database explorer presentation **(checkpoint)** | P1 (gated) | Present databases as a hierarchical explorer with connection-bound SQL consoles and results in the bottom dock. |
| P5-012 | Editor interface polish | P1 | Refine the editor surface and its popups into one consistent, quiet presentation. |
| P5-013 | Tool views and status bar polish | P1 | Bring Git, Search, AI, Structure, Dependencies and Resources to the shared presentation and finish the status bar. |
| P5-014 | Context menus, keyboard shortcuts and keymaps | P1 | Make every action reachable consistently by menu, palette and keyboard, with discoverable and editable shortcuts. |
| P5-015 | Splash, welcome, recent projects and first launch | P1 | Polish the first minutes: splash, welcome, recent projects, opening a project, session restoration and first-launch setup. |
| P5-016 | Errors, progress, cancellation and recovery workflows | P1 | Make failures understandable and recoverable, and make background work visible and cancellable. |
| P5-017 | Accessibility, input, scaling and platform conventions **(checkpoint)** | P0 | Verify and complete accessibility, international input, scaling and native conventions on each platform. |
| P5-018 | UI performance verification against Phase 4H budgets | P0 | Confirm the Architect workbench preserves the Phase 4H resource budgets and fix regressions. |
| P5-019 | Daily-driver dogfooding and experimental artefacts | P0 | Use Sorite for real work across the corpus and on real machines, and keep experimental archives flowing for hands-on testing. |
| P5-020 | Independent Phase 5 acceptance **(checkpoint)** | P0 | Trace every Phase 5 requirement to evidence, publish the unified Architect reference and stop for owner review. |

## Completion

Phase 5 acceptance (P5-020) includes [phase-end product documentation](../development/product-documentation.md): the redesigned workbench means the screenshots of every feature guide are regenerated.

## After Phase 5

| Package | Title | Priority | Outcome |
|---|---|---|---|
| FINAL-001 | Final integrated acceptance and daily-driver readiness review **(checkpoint)** | P0 | Judge, across Phases 3 to 5 together, whether Sorite is a dependable daily-driver IDE, and hand over to ticket-driven development. |

No framework migration, broad backend expansion, production signing, public release or paid infrastructure is authorised. After the final acceptance, development moves to tickets and release readiness.

## Amendment 2026-12-23: adaptive hybrid intelligence

[Adaptive hybrid intelligence](../architecture/adaptive-hybrid-intelligence.md) adds settings and readiness/status polish to 009/010/013, UI performance and dogfooding to 018/019, with physical qualification at FINAL-000.

## Amendment 2026-12-23: verified hybrid intelligence

Expose only validated existing Economy/Adaptive/Full modes (P5-009/010/013) with explicit readiness, scope, provenance and trade-offs; never present unverified promotion as full semantic coverage. Recheck correctness and interaction budgets in 018/019 and physical qualification FINAL-000. See /docs/docs/architecture/adaptive-hybrid-intelligence.md.

## Amendment 2026-12-23: analyser feature ownership and selectable runtimes

P5-009/010 expose common feature ownership and provider-specific validated settings, effective state and restart/coverage trade-offs, plus existing cross-language interpreter/SDK/environment selection. See [shared specification](../architecture/adaptive-hybrid-intelligence.md#analyser-feature-ownership-and-selectable-runtimes). Preserve permission and correctness requirements.

## Amendment 2026-12-23: optional tooling and launched application monitor

P5-008/013 polish the existing P4-037A run-specific Application Monitor (CPU/memory/history, process tree, masked launch environment, profiler actions and unavailable states) within Run/Debug/Profiler/Resources. P5-010 integrates discovered/managed tool inventory, first-open plan, install/repair/remove/version pins, disk usage and optional profiler provisioning with existing unified settings. No new shell, sampler or release work.
