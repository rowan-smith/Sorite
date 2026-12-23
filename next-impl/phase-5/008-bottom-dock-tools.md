# P5-008 — Terminal, Problems, Output, Tests and profiling presentation

**Task identifier:** P5-008. **Phase:** Phase 5 — UI, UX and daily-driver maturity. **Priority:** P1.

## Objective

Polish the remaining bottom-dock tools with consistent controls and real execution state.

## Relevant architectural context

Phase 5 spec 6.

## Dependencies and prerequisites

P5-007.

## Existing implementation to inspect or reuse

Terminal, Problems, Output, Test explorer and profiling views.

## Functional requirements

- Terminal: tabs and splits, clear session state, search, selection and links as delivered, in the shared look.
- Problems: grouping by project and file, severity filters, inspection source and certainty.
- Output: named channels with bounded scrollback and filters.
- Tests: tree with states, durations, history and run controls.
- Profiling views restyled with the shared components.
- Every control reflects real state; nothing is decorative.

## Architectural and integration requirements

- Shared list, tree and toolbar components only.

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

- No new capabilities.

## Required automated and manual tests

- Workflow and screenshot tests per tool.

## Measurable acceptance criteria

- The audit items from P5-001 for these views are closed.

## Required documentation and ADR updates

- guides.

## Known risks and limitations

- None beyond scope control.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-5.md. Load only the skills named here: end-to-end-testing, visual-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P5-008 to the ledger /docs/docs/roadmap/phase-5-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase5(008): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11. The rules for every package (unified-ui.md#rules) apply. Phase 5 is now the **polish phase** of the unified UI. The reference is /docs/docs/roadmap/unified-ui.md and the prototype, which replace the Architect values in this file (colours, sizes, rail contents, settings grouping); the frontend is the native workbench (ADR 0044), so WebView-specific wording here (React, CSS, Vitest, bundle size) reads as its native equivalent. Start from the inventory in unified-ui-validation.md: verify what earlier packages delivered, finish what is missing, polish, and never rebuild a complete area; if nothing remains, record the evidence and close. Delivered earlier: Problems, Run, Terminal, Output, Tests and profiling in the dock (NF-015, NF-016, Phase 3 026 to 033, P4-016, P4-024, P4-025). Remaining here: consistent controls and states across the dock tools.

## Amendment 2026-12-23: optional tooling and launched application monitor

Polish P4-037A Application Monitor and links from Run/Debug/Profiler/Resources using shared dock and views: CPU/memory history, observed peaks, process tree, launch details and redacted environment, supported live attach/launch-only controls, missing-tool and permission states. Show actual metrics/units and profiler overhead, accessible text equivalents and final run summary. Reuse existing sampler/capture state; no duplicate dock or telemetry.
