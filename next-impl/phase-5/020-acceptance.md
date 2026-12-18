# P5-020 — Independent Phase 5 acceptance

**Task identifier:** P5-020. **Phase:** Phase 5 — UI, UX and daily-driver maturity. **Priority:** P0.

## Objective

Trace every Phase 5 requirement to evidence, publish the unified Architect reference and stop for owner review.

## Relevant architectural context

Phase 5 spec 10.

## Dependencies and prerequisites

All Phase 5 packages complete, blocked with a recorded dependency, or deferred by the owner.

## Existing implementation to inspect or reuse

phase-5.md; ledger; architect.md; screenshots.

## Functional requirements

- Requirement-by-requirement acceptance report with test and screenshot evidence.
- The final Architect reference.
- Performance comparisons.
- Blocked requirements and design deviations for owner decision.
- Updated documentation and limitations.

## Architectural and integration requirements

- No feature work beyond acceptance fixes.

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

- No release.

## Required automated and manual tests

- Full CI on all platforms, visual suite, corpus run, docs build.

## Measurable acceptance criteria

- No requirement lacks a status.

## Required documentation and ADR updates

- Ledger acceptance report.
- remaining-roadmap.md status.

## Known risks and limitations

- As for earlier acceptances.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-5.md. Load only the skills named here: code-review, documentation, visual-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P5-020 to the ledger /docs/docs/roadmap/phase-5-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase5(020): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
- **Review checkpoint: stop after this package.** End of Phase 5. The final integrated acceptance follows only with the owner's approval. Follow the checkpoint protocol in /next-impl/README.md and wait for the owner's approval before the next package.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11. The rules for every package (unified-ui.md#rules) apply. Phase 5 is now the **polish phase** of the unified UI. The reference is /docs/docs/roadmap/unified-ui.md and the prototype, which replace the Architect values in this file (colours, sizes, rail contents, settings grouping); the frontend is the native workbench (ADR 0044), so WebView-specific wording here (React, CSS, Vitest, bundle size) reads as its native equivalent. Start from the inventory in unified-ui-validation.md: verify what earlier packages delivered, finish what is missing, polish, and never rebuild a complete area; if nothing remains, record the evidence and close. Acceptance uses the U23 criteria and produces the U24 implementation report: summary of UI changes, features integrated, features incomplete or unavailable, architectural changes and justification, removed or consolidated components, test results, before-and-after measurements, remaining defects and follow-up. Visual similarity alone does not complete the initiative.
