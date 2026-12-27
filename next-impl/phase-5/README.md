# Phase 5 — UI, UX and daily-driver maturity: execution queue

Requested by the owner on 2026-12-09 as the Architect UI and UX maturity phase. Starts only after the owner accepts Phase 4H (P4H-017). It is not a frontend rewrite: the Tauri, Wry, React and CodeMirror architecture and the authoritative Rust core stay. Reuse existing services and commands; never copy mock data from a prototype or drop an existing capability because a prototype omitted it. Package 011 depends on the database capability and is skipped with a recorded dependency if that was not approved.

Canonical requirements: /docs/docs/roadmap/phase-5.md. Evidence ledger: /docs/docs/roadmap/phase-5-validation.md. Programme order and checkpoint protocol: /next-impl/README.md. This directory is a temporary operational queue; permanent documentation lives under /docs/docs/.

## Worker protocol

1. Read AGENTS.md, /.skills/README.md, this README and **only the lowest remaining numbered file** in this directory, then the matching part of the canonical requirements and the skills the file names.
2. Check the file's dependencies against the ledgers and the code. The repository is the source of truth: reuse what exists, do not repeat delivered work, and do not assume planned work was delivered.
3. Implement the smallest cohesive slice that meets every requirement in the file, with error paths, tests and canonical documentation. Record significant decisions as proposed ADRs using the next free ADR number at the time of writing.
4. Run the checks below and record exact commands and real outcomes in the ledger. Never invent a result. Never weaken a test or a security control to pass.
5. Commit as `phase5(NNN): …` and delete the completed file and its line below in the same commit. A blocked package keeps its file with a blocker note; stop work that depends on it and tell the owner.
6. Stop at every checkpoint marked below and wait for the owner. No merge to main, force push, tag, release, signing or publication.

## Checks

- Rust: `cargo fmt --all -- --check`; `cargo clippy --locked --all-targets -- -D warnings` and `cargo test --locked` for affected crates (flags as CI uses them).
- WebView workbench, when touched: in `apps/desktop-web` run `npm ci`, `npm run check`, `npm test`, `npm run build`, then the locked cargo clippy and tests in `src-tauri` and `session-host`.
- Classify new test targets in `tools/ci/test-tiers.toml`; follow /docs/docs/testing/ci-strategy.md for which tier runs when. Real tools and other operating systems run in the extended tier at checkpoints.
- Docs: `cd docs && npm ci && npm run build`. Never commit generated output.
- Performance numbers are advisory and are never a CI, merge or release gate. Deterministic resource-safety checks may gate.

## Order

- 001: Reconciliation, UX audit and the Architect reference (`001-reconciliation-architect-reference.md`; depends: Phase 4E accepted by the owner (P4E-900) or skipped by the owner (amendment 2026-12-19). The Architect design artefacts, or the owner's confirmation that none are needed)
- 002: Design tokens, Architect themes and shared components (`002-design-tokens-themes-components.md`; depends: P5-001)
- 003: Visual and functional UI regression infrastructure (`003-visual-regression-testing.md`; depends: P5-002)
- 004: Top toolbar and application menu (`004-toolbar-hamburger-menu.md`; depends: P5-002, P5-003)
- 005: Navigation rails, tool windows and layout persistence (`005-rails-tool-windows-layout.md`; depends: P5-004)
  - **Checkpoint: stop for owner review.** Design system and workbench frame (001–005): visual direction, accessibility of the shared components and regression infrastructure confirmed by the owner before the views are rebuilt on them.
- 006: Project explorer: Project View, All Files and Open Files (`006-project-explorer.md`; depends: P5-005; P4-007 to P4-009)
- 007: Bottom dock and debugger presentation (`007-bottom-dock-debugger.md`; depends: P5-005)
- 008: Terminal, Problems, Output, Tests and profiling presentation (`008-bottom-dock-tools.md`; depends: P5-007)
- 009: Unified Settings and Customisation hub (`009-settings-hub.md`; depends: P5-005)
- 010: Languages and SDKs, extensions, themes and run configuration sections (`010-development-settings-sections.md`; depends: P5-009; Phase 3 013D; P4-035, P4-037)
- 011: Database explorer presentation (`011-database-explorer.md`; depends: P4-028, P4-029; P5-005, P5-009)
  - **Checkpoint: stop for owner review.** Explorer, docks, settings and development tools (006–011): workflow review on the corpus and owner review of any proposed design deviations.
- 012: Editor interface polish (`012-editor-polish.md`; depends: P5-002, P5-003)
- 022: One snippet engine (`022-snippet-engine.md`; depends: P5-012; approved 2026-12-27)
- 013: Tool views and status bar polish (`013-tool-views-status-bar.md`; depends: P5-005, P5-012)
- 014: Context menus, keyboard shortcuts and keymaps (`014-menus-shortcuts-keymaps.md`; depends: P5-009)
- 023: Converters for themes, keymaps and snippets of other editors (`023-theme-keymap-snippet-converters.md`; depends: P5-014, P5-022; approved 2026-12-27)
- 015: Splash, welcome, recent projects and first launch (`015-welcome-onboarding.md`; depends: P5-002, P5-010)
- 016: Errors, progress, cancellation and recovery workflows (`016-errors-progress-recovery.md`; depends: P5-002)
- 017: Accessibility, input, scaling and platform conventions (`017-accessibility-platform-conventions.md`; depends: P5-004 to P5-016)
  - **Checkpoint: stop for owner review.** Editor, views, onboarding and accessibility (012–017): cross-platform evidence and remaining accessibility gaps reviewed with the owner.
- 021: Delegated agent runs, deferred requirement; design and approval first (`021-delegated-agent-runs.md`; depends: P5-005, taken before P5-018)
- 018: UI performance verification against Phase 4H budgets (`018-ui-performance-verification.md`; depends: P5-017)
- 019: Daily-driver dogfooding and experimental artefacts (`019-dogfooding-artifacts.md`; depends: P5-018)
- 020: Independent Phase 5 acceptance (`020-acceptance.md`; depends: All Phase 5 packages complete, blocked with a recorded dependency, or deferred by the owner)
  - **Checkpoint: stop for owner review.** End of Phase 5. The final integrated acceptance follows only with the owner's approval.

## Amendment 2026-12-11: Phase 5 is the polish phase of the unified UI

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md). The unified interface is now built earlier: foundation and retrofit in `/next-impl/unified-ui/` (UI-001 to UI-008), then view by view in the native frontend, Phase 3 and Phase 4 packages. Consequences for this queue:

- The design reference is unified-ui.md and the prototype in /docs/static/design/. They replace the Architect values wherever a package names them (colours, sizes, rail contents, settings grouping).
- The frontend is the native workbench (ADR 0044). The first paragraph of this README and package texts that name Tauri, React, CodeMirror, CSS or Vitest are superseded: read them as their native equivalents (`ide-workbench`, `apps/desktop`, tokens as data, kittest and scene snapshots).
- Every package carries a section "Amendment 2026-12-11: unified UI integration" listing what was delivered earlier and what remains. A package verifies, finishes and polishes; it never rebuilds a complete area. If nothing remains, it records the evidence and closes.
- P5-017 is the full accessibility verification (U21), P5-018 the final performance comparison (U20), P5-020 the acceptance against U23 with the implementation report of U24.
- The order, dependencies and checkpoints below are unchanged.

## Amendment 2026-12-17: verification policy and frontend roles (ADR 0098)

Standing owner decisions ([ADR 0098](/docs/docs/adr/0098-verification-policy-and-frontend-roles.md)). No package in this queue stays open solely because owner-run, manual hardware or physical-machine evidence is unavailable. Such checks (hardware performance, manual accessibility and screen readers, input methods, GPU, scaling, HiDPI and multi-monitor, physical install and launch, manual OS integration, owner-run kit items) are deferred, not waived, to the final Phase 5 production qualification checkpoint (FINAL-000, `next-impl/phase-5-final/000-deferred-owner-hardware-verification.md`); a package lists any such item there and closes on its automated evidence. Automated correctness, security, integration and applicable CI verification remain mandatory and are not weakened. The native frontend is the default desktop IDE; the WebView frontend is the foundation for the future browser and cloud IDE. No public release is authorised.

## Amendment 2026-12-19: Phase 4E precedes Phase 5

Requested by the owner on 2026-12-19. Phase 4E (first-party extensions, `../phase-4e/`) now sits between Phase 4H and Phase 5. Wherever this queue says Phase 5 starts after the owner accepts Phase 4H (P4H-017), read: after the owner accepts Phase 4E (P4E-900), or after the owner decides to skip Phase 4E. The polish packages include the views that Phase 4E extensions deliver.

## Amendment 2026-12-23: adaptive hybrid intelligence

Apply /docs/docs/architecture/adaptive-hybrid-intelligence.md to P5-009/010/013 (settings and status), P5-018/019 (budget recheck and dogfooding); FINAL-000 verifies physical platforms. Expose only validated modes and honest scope/readiness.
