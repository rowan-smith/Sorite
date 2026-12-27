# P5-012 — Editor interface polish

**Task identifier:** P5-012. **Phase:** Phase 5 — UI, UX and daily-driver maturity. **Priority:** P1.

## Objective

Refine the editor surface and its popups into one consistent, quiet presentation.

## Relevant architectural context

Phase 5 spec 8.

## Dependencies and prerequisites

P5-002, P5-003.

## Existing implementation to inspect or reuse

Editor chrome, tabs, breadcrumbs, gutters, CodeMirror theme and tooltip extensions.

## Functional requirements

- Tabs with file icons, dirty and pinned indicators, overflow behaviour and 35 px height.
- Breadcrumbs, split editors, gutters, folding, inlay hints and code lenses styled from tokens.
- Syntax and semantic highlighting mapped to both Architect themes.
- Standardised completion list, hover documentation, signature help, quick-fix and refactoring previews, tooltips, and empty and error states.

## Architectural and integration requirements

- Styling only; no change to document or revision handling.

## Performance and resource requirements

- Typing and scroll measurements compared with the 4H budgets.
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

- No new editor features.

## Required automated and manual tests

- Screenshot tests for each popup and state.
- Typing benchmark before and after.

## Measurable acceptance criteria

- Typing p95 is within the 4H budget or the difference is explained and accepted.

## Required documentation and ADR updates

- architect.md.

## Known risks and limitations

- Decoration cost; measured.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-5.md. Load only the skills named here: visual-testing, performance.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P5-012 to the ledger /docs/docs/roadmap/phase-5-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase5(012): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11. The rules for every package (unified-ui.md#rules) apply. Phase 5 is now the **polish phase** of the unified UI. The reference is /docs/docs/roadmap/unified-ui.md and the prototype, which replace the Architect values in this file (colours, sizes, rail contents, settings grouping); the frontend is the native workbench (ADR 0044), so WebView-specific wording here (React, CSS, Vitest, bundle size) reads as its native equivalent. Start from the inventory in unified-ui-validation.md: verify what earlier packages delivered, finish what is missing, polish, and never rebuild a complete area; if nothing remains, record the evidence and close. Delivered earlier: editor chrome and popups on tokens (UI-007, NF-013, NF-014, P4-023). Remaining here: the polish this package describes, against U8.

## Amendment 2026-12-27: open parts of Phase 4

From /docs/docs/roadmap/phase-4-validation.md#p4-043-assigned.

- Exact scroll position and further selections come back after a restart (P4-010).
