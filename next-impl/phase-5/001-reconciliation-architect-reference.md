# P5-001 — Reconciliation, UX audit and the Architect reference

**Task identifier:** P5-001. **Phase:** Phase 5 — UI, UX and daily-driver maturity. **Priority:** P0.

## Objective

Reconcile the Architect specification with the workbench as it exists after Phase 4H, audit the current UI, and write the single Architect reference that every later package implements.

## Relevant architectural context

Phase 5 spec 1, 2 and 10. The spec refers to the agreed Architect V3–V3.6 design direction; no mock-ups or prototype for it are in the repository at planning time, so the owner must supply them or confirm that the specification text is the whole reference. Phase 3 011 and 035 and Phase 4 already deliver docking, rails, welcome, settings and context menus functionally.

## Dependencies and prerequisites

Phase 4E accepted by the owner (P4E-900), or the owner's decision to skip Phase 4E (amendment 2026-12-19; previously Phase 4H, P4H-017). The Architect design artefacts, or the owner's confirmation that none are needed.

## Existing implementation to inspect or reuse

apps/desktop-web/src/workbench (App.tsx, dock.ts, tabsModel.ts, commandModel.ts, views); custom CSS and theme handling; architecture/theming.md; ADR 0040; docs/docs/BRANDING.md.

## Functional requirements

- A traceability table of every Architect requirement: present, partial, missing, or conflicting with existing capability.
- An audit of each existing view for inconsistency in typography, spacing, icons, controls, empty and error states and keyboard access, with screenshots.
- The Architect reference page: principles, layout map (toolbar, rails, docks, status bar), reference dimensions (44 px toolbar, 41 px rails, 38 px panel headers, 35 px editor tabs, 27 px status bar) and how they scale, colour roles with the dark reference values from the spec, typography, icon rules and interaction patterns.
- A list of proposed deviations where the prototype omits an existing capability or conflicts with accessibility, for owner review; existing capabilities are never dropped silently.
- A before baseline of process-tree memory, startup and responsiveness for later comparison.

## Architectural and integration requirements

- This is a UI and UX maturity phase on the approved Tauri, Wry, React and CodeMirror frontend; no rewrite.
- No mock data is ever copied from a prototype into the product.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No implementation of visual changes.

## Required automated and manual tests

- None beyond capturing the baseline and screenshots with the existing harness.

## Measurable acceptance criteria

- Every Architect requirement has a status.
- The reference page is approved by the owner or its open questions are listed.

## Required documentation and ADR updates

- New docs/docs/architecture/architect.md.
- New ledger docs/docs/roadmap/phase-5-validation.md.

## Known risks and limitations

- Without the design artefacts, visual details beyond the specification text are decisions for the owner, not guesses.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-5.md. Load only the skills named here: architecture, documentation, accessibility-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P5-001 to the ledger /docs/docs/roadmap/phase-5-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase5(001): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-09

Phase 5 must not start before the final decision gate of the frontend feasibility experiment (/docs/docs/roadmap/frontend-feasibility.md). If a migration is approved, this queue is re-planned for the chosen frontend first.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11. The rules for every package (unified-ui.md#rules) apply. Phase 5 is now the **polish phase** of the unified UI. The reference is /docs/docs/roadmap/unified-ui.md and the prototype, which replace the Architect values in this file (colours, sizes, rail contents, settings grouping); the frontend is the native workbench (ADR 0044), so WebView-specific wording here (React, CSS, Vitest, bundle size) reads as its native equivalent. Start from the inventory in unified-ui-validation.md: verify what earlier packages delivered, finish what is missing, polish, and never rebuild a complete area; if nothing remains, record the evidence and close. Delivered earlier: the reference (unified-ui.md), the audit and inventory (UI-001). Remaining here: refresh the inventory after Phase 4H, list every gap against U3 to U21, and assign each to a Phase 5 package. The design-reference blocker is cleared: the owner decided on 2026-12-11 that the HTML prototype is the reference.
