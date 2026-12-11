# P4H-002 — Performance regression infrastructure

**Task identifier:** P4H-002. **Phase:** Phase 4H — Performance, reliability and hardening. **Priority:** P0.

## Objective

Keep performance visible over time with stored raw results, workload budgets and leak detection, without timing gates on shared runners.

## Relevant architectural context

Phase 4H spec 10; AGENTS.md forbids numeric benchmark gates. One resource-safety check already gates CI (web process growth after memory cycles).

## Dependencies and prerequisites

P4H-001.

## Existing implementation to inspect or reuse

ci.yml; tools/ci selection; docs/docs/roadmap/data; existing memory-cycle gate.

## Functional requirements

- A scheduled and on-demand workflow that runs the suite and stores raw results with commit and environment as artefacts and, for milestone commits, in the repository data directory.
- A comparison report against the previous milestone showing distributions and flagging differences larger than measured noise for human review.
- Workload-specific advisory budgets.
- Deterministic resource-safety checks that may gate: bounded growth over repeated cycles, queue and cache bounds, process and handle counts returning to baseline.
- A written procedure for investigating a flagged regression before accepting it.

## Architectural and integration requirements

- Timing results never fail a build; only deterministic safety checks do.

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

- No paid benchmarking service.

## Required automated and manual tests

- The comparison tool on synthetic data with known shifts.
- Leak detector on a deliberately leaking test build.

## Measurable acceptance criteria

- Two consecutive scheduled runs produce a comparison report.
- Each gating check is shown to be deterministic over repeated runs.

## Required documentation and ADR updates

- testing/ci-strategy.md.
- development/benchmarking.md.

## Known risks and limitations

- Hosted-runner variance; hence advisory flags only.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4h.md. Load only the skills named here: ci-cd, performance, test-selection.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4H-002 to the ledger /docs/docs/roadmap/phase-4h-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4h(002): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. The stored workloads include tool-window switching, tree and grid virtualisation at scale, Search Everywhere and a notification flood.

## Amendment 2026-12-11: appearance and icon packs

Requested by the owner on 2026-12-11; ADR 0065 accepted with conditions the same day (/docs/docs/adr/0065-appearance-packs-and-semantic-icons.md). Specification /docs/docs/architecture/appearance-packs.md; order of work /docs/docs/roadmap/appearance-packs.md#4-order-of-work-in-the-queues. Add the appearance benchmarks (resolution, table build, raster, large-tree scroll with a pack, live switch) and total resource accounting (tables, interned keys, parsed trees, queued jobs, CPU raster buffers, GPU textures) to the regression harness; advisory only.
