# P5-013 — Tool views and status bar polish

**Task identifier:** P5-013. **Phase:** Phase 5 — UI, UX and daily-driver maturity. **Priority:** P1.

## Objective

Bring Git, Search, AI, Structure, Dependencies and Resources to the shared presentation and finish the status bar.

## Relevant architectural context

Phase 5 spec 8.

## Dependencies and prerequisites

P5-005, P5-012.

## Existing implementation to inspect or reuse

Each view's components; status bar.

## Functional requirements

- Each view rebuilt on shared components with consistent headers, toolbars, filters and empty states, using existing services only.
- Status bar as one compact 27 px row: left, vertically centred Trusted and Index Ready indicators reflecting real state; right, line and column, encoding, indentation and language mode.
- The duplicated branch indicator and any Follow Active File text are removed from the status bar.
- Background-task indicator with progress and cancel remains reachable.

## Architectural and integration requirements

- Indicators read real core state; nothing is static text.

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

- Workflow and screenshot tests.
- Status indicators under restricted, indexing and index-failed states.

## Measurable acceptance criteria

- Audit items for these views are closed.

## Required documentation and ADR updates

- architect.md.

## Known risks and limitations

- None beyond scope control.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-5.md. Load only the skills named here: visual-testing, end-to-end-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P5-013 to the ledger /docs/docs/roadmap/phase-5-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase5(013): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). Tool views and status items are registered contributions (PF-010).
