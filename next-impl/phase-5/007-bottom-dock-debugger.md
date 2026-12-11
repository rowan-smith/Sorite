# P5-007 — Bottom dock and debugger presentation

**Task identifier:** P5-007. **Phase:** Phase 5 — UI, UX and daily-driver maturity. **Priority:** P1.

## Objective

Move debugging into the shared bottom dock with a consistent session layout and a dedicated predictive section.

## Relevant architectural context

Phase 5 spec 6. Debug views exist; predictions carry observed, static and speculative classes (P4-027).

## Dependencies and prerequisites

P5-005.

## Existing implementation to inspect or reuse

Debug views and commands; prediction rendering; gutter markers.

## Functional requirements

- A shared bottom dock hosting Terminal, Debug, Problems, Output, Tests and Data or Query Results.
- Debug panel: session controls, frames and call stack, variables, watches, breakpoints and a predictive analysis section; stepping, continue, pause, stop and other adapter-supported actions.
- Breakpoint gutter markers and execution-line highlight retained.
- Observed values, static analysis and speculative predictions visually distinct; no permanent predictive cards in source text.
- Opening the Debug panel starts nothing; switching to Terminal stops nothing.

## Architectural and integration requirements

- Presentation only; debugger state stays in the core.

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

- No new debugger capabilities.

## Required automated and manual tests

- Real sessions in at least three ecosystems through the new layout.
- Panel switching with a live session.
- Screenshot tests.

## Measurable acceptance criteria

- A session started before switching panels is still paused at the same frame afterwards.
- Each prediction shows its class.

## Required documentation and ADR updates

- guides/debugging.md.
- architect.md.

## Known risks and limitations

- Dense information in limited height; the reference defines priorities and overflow.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-5.md. Load only the skills named here: end-to-end-testing, accessibility-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P5-007 to the ledger /docs/docs/roadmap/phase-5-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase5(007): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11. The rules for every package (unified-ui.md#rules) apply. Phase 5 is now the **polish phase** of the unified UI. The reference is /docs/docs/roadmap/unified-ui.md and the prototype, which replace the Architect values in this file (colours, sizes, rail contents, settings grouping); the frontend is the native workbench (ADR 0044), so WebView-specific wording here (React, CSS, Vitest, bundle size) reads as its native equivalent. Start from the inventory in unified-ui-validation.md: verify what earlier packages delivered, finish what is missing, polish, and never rebuild a complete area; if nothing remains, record the evidence and close. Delivered earlier: the Debugger workspace in the bottom dock (NF-017, Phase 3 019 and 020, P4-026, P4-027). Remaining here: layout polish and consistency of debugger state across gutter, inline values, toolbar and dock.
