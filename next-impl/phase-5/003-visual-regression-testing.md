# P5-003 — Visual and functional UI regression infrastructure

**Task identifier:** P5-003. **Phase:** Phase 5 — UI, UX and daily-driver maturity. **Priority:** P0.

## Objective

Add screenshot-based visual regression tests and workflow tests so later packages cannot silently break appearance or behaviour.

## Relevant architectural context

Phase 5 spec 9. Rendering is not compared with screenshots today (limitations: Engineering).

## Dependencies and prerequisites

P5-002.

## Existing implementation to inspect or reuse

Existing in-page self-test, real-window scripts under Xvfb, Playwright availability; visual-testing skill.

## Functional requirements

- Deterministic screenshot tests of components and key screens in both Architect themes, with fixed fonts, sizes and data from real backend fixtures.
- A review workflow for intended changes.
- Scripted end-to-end workflow tests for the main paths that later packages extend.
- Screenshots stored as evidence for the acceptance report.

## Architectural and integration requirements

- Tests run against the real workbench with the real core, not mock data.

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

- No pixel gates across different operating systems; comparisons are per platform image set.

## Required automated and manual tests

- The harness's own stability over repeated runs.

## Measurable acceptance criteria

- Repeated runs on the same commit produce no differences.
- The suite runs in the deep tier within a recorded time.

## Required documentation and ADR updates

- testing/index.md and ci-strategy.md.

## Known risks and limitations

- Font rendering differences cause flakiness; pin fonts and tolerances.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-5.md. Load only the skills named here: visual-testing, end-to-end-testing, ci-cd.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P5-003 to the ledger /docs/docs/roadmap/phase-5-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase5(003): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11. The rules for every package (unified-ui.md#rules) apply. Phase 5 is now the **polish phase** of the unified UI. The reference is /docs/docs/roadmap/unified-ui.md and the prototype, which replace the Architect values in this file (colours, sizes, rail contents, settings grouping); the frontend is the native workbench (ADR 0044), so WebView-specific wording here (React, CSS, Vitest, bundle size) reads as its native equivalent. Start from the inventory in unified-ui-validation.md: verify what earlier packages delivered, finish what is missing, polish, and never rebuild a complete area; if nothing remains, record the evidence and close. Delivered earlier: scene snapshots and UI tests of the native frontend queue and UI-003. Remaining here: complete visual coverage of every tool window, dialog and state in both themes against the reference, and workflow tests for the U23 critical workflows.

## Amendment 2026-12-11: appearance and icon packs

Requested by the owner on 2026-12-11; ADR 0065 accepted with conditions the same day (/docs/docs/adr/0065-appearance-packs-and-semantic-icons.md). Specification /docs/docs/architecture/appearance-packs.md; order of work /docs/docs/roadmap/appearance-packs.md#4-order-of-work-in-the-queues. This package comes before P5-010 and provides the shared visual regression harness that pack management builds on. Cover the built-in packs and the P4-035 test pack in the explorer, tabs, completion, structure and navigation results, in dark, light and high contrast at three icon sizes; check that packs never change accessible names, focus order or safety chrome; run the hostile-pack corpus in CI. Later packages add their own scenes.
