# P5-018 — UI performance verification against Phase 4H budgets

**Task identifier:** P5-018. **Phase:** Phase 5 — UI, UX and daily-driver maturity. **Priority:** P0.

## Objective

Confirm the Architect workbench preserves the Phase 4H resource budgets and fix regressions.

## Relevant architectural context

Phase 5 spec 9.

## Dependencies and prerequisites

P5-017.

## Existing implementation to inspect or reuse

Phase 4H suite and budgets; P5-001 baseline.

## Functional requirements

- Rerun the Phase 4H suite and compare process-tree memory, startup and responsiveness with the pre-Phase 5 baseline.
- Verify lazy tool windows, bounded caches and results and minimal re-rendering with counters.
- Investigate and fix regressions larger than measured noise, or record an owner-accepted trade-off.

## Architectural and integration requirements

- No budget is met by removing functionality or safety.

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

- No new optimisation projects.

## Required automated and manual tests

- The benchmark suite and idle-activity assertions.

## Measurable acceptance criteria

- A before and after table with every metric and a disposition for each regression.

## Required documentation and ADR updates

- performance.md.

## Known risks and limitations

- Visual richness costs memory; decisions are explicit.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-5.md. Load only the skills named here: performance.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P5-018 to the ledger /docs/docs/roadmap/phase-5-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase5(018): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11. The rules for every package (unified-ui.md#rules) apply. Phase 5 is now the **polish phase** of the unified UI. The reference is /docs/docs/roadmap/unified-ui.md and the prototype, which replace the Architect values in this file (colours, sizes, rail contents, settings grouping); the frontend is the native workbench (ADR 0044), so WebView-specific wording here (React, CSS, Vitest, bundle size) reads as its native equivalent. Start from the inventory in unified-ui-validation.md: verify what earlier packages delivered, finish what is missing, polish, and never rebuild a complete area; if nothing remains, record the evidence and close. This package is the final U20 comparison: every measure against the UI-001 baseline and the Phase 4H budgets, regressions investigated and fixed or explained.

## Amendment 2026-12-11: appearance and icon packs

Requested by the owner on 2026-12-11; ADR 0065 accepted with conditions the same day (/docs/docs/adr/0065-appearance-packs-and-semantic-icons.md). Specification /docs/docs/architecture/appearance-packs.md; order of work /docs/docs/roadmap/appearance-packs.md#4-order-of-work-in-the-queues. Verify the appearance targets (specification section 12) with total resource accounting, with and without a third-party pack: startup, settled memory, large tree, scrolling and live switching. They are targets to verify, not results.

## Amendment 2026-12-12: unified agentic workbench (ADRs 0080, 0081, 0082)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-workbench.md#owner-decision-2026-12-12, queue /next-impl/agentic-workbench/). UI performance verification includes long conversations, streaming and the Agents window while agents run.
