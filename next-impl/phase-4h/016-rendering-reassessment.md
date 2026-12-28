# P4H-016 — Evidence-based rendering architecture reassessment

**Task identifier:** P4H-016. **Phase:** Phase 4H — Performance, reliability and hardening. **Priority:** P2 (assessment only).

## Objective

Reassess the rendering architecture from Phase 4H evidence and give a recommendation, without starting any migration.

## Relevant architectural context

Phase 4H spec 7, conditional; no framework rewrite is authorised. ADR 0027–0029 record the current decision.

## Dependencies and prerequisites

P4H-003 to P4H-008.

## Existing implementation to inspect or reuse

ADR 0027, 0028, 0029; 2.5 feasibility records; Phase 4H results.

## Functional requirements

- Compare measured results with long-term goals for performance, accessibility, maintainability and extensibility.
- Where a significant limitation remains, list options (further optimisation, alternative editor rendering, hybrid native editor with WebView workbench, other runtimes, embeddable engine progress, GPU rendering) with migration cost, accessibility, text and IME, security and maintenance.
- Isolated prototypes only where the evidence shows a material limitation and the owner agrees to the experiment.

## Architectural and integration requirements

- The default outcome is to keep the current architecture.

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

- No migration or rewrite.

## Required automated and manual tests

- Any prototype has a reproducible benchmark.

## Measurable acceptance criteria

- A written recommendation with evidence and a recorded owner decision.

## Required documentation and ADR updates

- Ledger.
- Proposed ADR only if a change is recommended.

## Known risks and limitations

- Assessment bias toward novelty; the bar is measured, material limitation.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4h.md. Load only the skills named here: architecture, performance.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4H-016 to the ledger /docs/docs/roadmap/phase-4h-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4h(016): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-09

The owner brought the rendering reassessment forward. It is now carried out by the frontend feasibility experiment (/docs/docs/roadmap/frontend-feasibility.md), which decides the frontend direction before Phase 5. This package is reduced to confirming that decision against the Phase 4H measurements and recording any new evidence; it does not reopen the question without it.

## Amendment 2026-12-25: EM-016 follow-up

Use EM-015 matched attribution (~10.5 MiB native presentation growth, including driver allocations, glyph atlas, fonts and resident UI code) to guide targeted profiling in the existing egui frontend. Separate software renderer, physical GPU, shared driver mappings and Sorite-owned resources. Measure atlas/font/cache lifetimes, idle/active PSS or platform metric, first frame, input/frame latency, scaling and visual correctness. Optimise only measured causes with tests; no frontend replacement or unapproved rendering migration. Physical verification remains under FINAL-000.

## From the review after P4H-008

- One very long line: typing and going to its end are 0.5 to 0.8 ms slower (p95) than before Phase 4H, in five of five runs, cause unknown (/docs/docs/roadmap/phase-4h-validation.md#p4h-008-block).
