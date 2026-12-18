# P5-015 — Splash, welcome, recent projects and first launch

**Task identifier:** P5-015. **Phase:** Phase 5 — UI, UX and daily-driver maturity. **Priority:** P1.

## Objective

Polish the first minutes: splash, welcome, recent projects, opening a project, session restoration and first-launch setup.

## Relevant architectural context

Phase 5 spec 8; owner brief on first-launch setup. Functional versions come from Phase 3 035 and 038 and P4-010; the unfamiliar-repository flow from P4-037.

## Dependencies and prerequisites

P5-002, P5-010.

## Existing implementation to inspect or reuse

Welcome and recent-project code; splash; session restore; toolchain summary.

## Functional requirements

- Splash and welcome in the Architect style with real startup stages and no artificial delay.
- Recent projects with search, pin, remove and missing-path handling.
- Opening a project leads to the requirement summary and approved setup without leaving the flow.
- First launch: theme choice, keymap choice, privacy and trust explanation, optional toolchain overview; each step skippable.
- Session restoration with a clear way to start clean.

## Architectural and integration requirements

- The welcome screen starts no services.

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

- No telemetry prompts; no account.

## Required automated and manual tests

- First-launch flow on a clean profile.
- Startup measurements before and after.

## Measurable acceptance criteria

- Startup to first frame and to usable editor are within the 4H budgets or explained.

## Required documentation and ADR updates

- getting-started pages.

## Known risks and limitations

- Onboarding length; keep it short.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-5.md. Load only the skills named here: end-to-end-testing, performance.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P5-015 to the ledger /docs/docs/roadmap/phase-5-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase5(015): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11. The rules for every package (unified-ui.md#rules) apply. Phase 5 is now the **polish phase** of the unified UI. The reference is /docs/docs/roadmap/unified-ui.md and the prototype, which replace the Architect values in this file (colours, sizes, rail contents, settings grouping); the frontend is the native workbench (ADR 0044), so WebView-specific wording here (React, CSS, Vitest, bundle size) reads as its native equivalent. Start from the inventory in unified-ui-validation.md: verify what earlier packages delivered, finish what is missing, polish, and never rebuild a complete area; if nothing remains, record the evidence and close. Delivered earlier: welcome state, recent projects and splash with the Sorite mark (Phase 3 035 and 038). Remaining here: first-minutes polish.
