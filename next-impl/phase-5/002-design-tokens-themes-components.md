# P5-002 — Design tokens, Architect themes and shared components

**Task identifier:** P5-002. **Phase:** Phase 5 — UI, UX and daily-driver maturity. **Priority:** P0.

## Objective

Implement the Architect design tokens, the Architect Dark and Light themes and a shared component set, and move existing views onto them.

## Relevant architectural context

Phase 5 spec 2. Application theme, editor syntax theme and extension decorations are separate layers (architecture/theming.md); existing themes must keep working.

## Dependencies and prerequisites

P5-001.

## Existing implementation to inspect or reuse

Theme model in ide-core and its WebView application; custom CSS; extensions/themes/solarized; existing reusable React components.

## Functional requirements

- Tokens for colour roles, typography, spacing, radii, borders, elevation, motion and sizes, as the single source for CSS.
- Architect Dark with the reference colours (background #181e27, panels #151b23, editor #1b222c, raised #222c38, borders #303b49, text #d5deeb, muted #8796aa, accent #79aafa, selection #293e57) and Architect Light designed to the same roles; both checked for contrast.
- Existing and extension themes mapped onto the token roles without loss.
- Shared components: buttons, icon buttons, inputs, selects, toggles, tabs, trees, lists, tables, menus, tooltips, dialogs, popovers, panel headers, toolbars, badges, progress and empty states, each with keyboard and screen-reader behaviour.
- One icon set with a licence review, sized and aligned consistently.
- Sorite branding: accumulation logo and the line "Intelligence by design" where the reference places them.

## Architectural and integration requirements

- No new UI framework or state library.
- Components are presentation only; state stays in the existing models and the Rust core.

## Performance and resource requirements

- Bundle size and render cost of the component set recorded against the baseline.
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

- No layout changes yet.

## Required automated and manual tests

- Component tests in Vitest including keyboard and ARIA roles.
- Contrast checks for both themes.
- Theme switch without restart.

## Measurable acceptance criteria

- No view uses a hard-coded colour, size or font outside tokens, enforced by a lint check.
- Both Architect themes meet the contrast level stated in the reference.

## Required documentation and ADR updates

- architecture/theming.md and architect.md.
- dependencies.md for the icon set.

## Known risks and limitations

- Migrating every view is broad; do it mechanically and view by view in this package's commits.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-5.md. Load only the skills named here: extensions-and-theming, accessibility-testing, unit-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P5-002 to the ledger /docs/docs/roadmap/phase-5-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase5(002): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). Chrome theming, icons and typography (audit R-29) build on the presentation registry (PF-010). Trust, AI approval and extension attribution chrome is never themeable or contributable.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11. The rules for every package (unified-ui.md#rules) apply. Phase 5 is now the **polish phase** of the unified UI. The reference is /docs/docs/roadmap/unified-ui.md and the prototype, which replace the Architect values in this file (colours, sizes, rail contents, settings grouping); the frontend is the native workbench (ADR 0044), so WebView-specific wording here (React, CSS, Vitest, bundle size) reads as its native equivalent. Start from the inventory in unified-ui-validation.md: verify what earlier packages delivered, finish what is missing, polish, and never rebuild a complete area; if nothing remains, record the evidence and close. Delivered earlier: tokens, Sorite Dark and Light, icon set and shared components (UI-002, UI-003). Remaining here: refine token values from accessibility findings and use, complete motion and density details, map late extension themes, extend the lint to views added since, final icon pass.

## Amendment 2026-12-11: appearance and icon packs

Requested by the owner on 2026-12-11; ADR 0065 accepted with conditions the same day (/docs/docs/adr/0065-appearance-packs-and-semantic-icons.md). Specification /docs/docs/architecture/appearance-packs.md; order of work /docs/docs/roadmap/appearance-packs.md#4-order-of-work-in-the-queues. Keep the procedural Sorite family as the default and complete it for every slot (file and folder, project and framework, workbench, symbol) consistent with Sorite Dark and Light. Add built-in High Contrast Dark and Light themes. Optionally add a colourful first-party pack with recognisable language and framework marks, each mark only after its entry in the marks register (provenance, copyright licence, trademark policy, permitted usage, attribution, decision). Generic glyphs from Lucide or Fluent only with a per-icon provenance record. Packs ship in the public mapping schema.
