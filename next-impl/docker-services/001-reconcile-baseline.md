# DS-001 — Reconcile the plan with the repository and record a baseline

**Task identifier:** DS-001. **Queue:** Docker services extension, Stage A. **Priority:** P2.

## Objective

Confirm, against the code at the time of starting, that the gap assessment in the plan still holds, apply the approved queue amendments, create the ledger and record a baseline for the measurements Stage E repeats.

## Relevant architectural context

Plan and gap assessment: /docs/docs/roadmap/docker-services.md. Contracts: /docs/docs/architecture/platform/services.md, ADR 0067, ADR 0068, ADR 0069 (accepted with amendments on 2026-12-11; the amendments bind this package). Owner proposal of 2026-12-11 (requirement ids R2 to R15 in the plan).

## Dependencies and prerequisites

- P4-035 complete (manifest views, install and lifecycle) and NF-022 complete (declarative views drawn natively).
- Owner decisions D1 to D9 of the plan recorded; ADRs 0067 to 0069 approved or amended.

## Existing implementation to inspect or reuse

- /docs/docs/roadmap/docker-services.md#gap-assessment
- `ide_core::presentation`, `ide_core::output`, `ide_core::access`, `ide_extensions` (format 4, `InstallId`), `ide_core::targets`
- PF-001 baseline harness (`tools/perf`), performance budgets B-1 to B-5

## Functional requirements

- Re-check every row of the gap table; mark rows closed by other work since 2026-12-11 and add any new gap, with file references.
- Verify the amendments applied at approval (ADR index, sidebar, master order, P4-028, P4-035, P4-036, P4-038, P4-039, P4-041, P4-043) still match, and correct any drift.
- Create /docs/docs/roadmap/docker-services-validation.md with the environment table.
- Baseline: idle memory and start-up with no Docker package, so DS-021 can state the package's incremental cost.

## Architectural and integration requirements

- No product code changes in this package.
- Nothing Docker-specific in `ide-core`, `ide-contracts` or a frontend crate; Docker logic lives in the Docker package and its provider crate.
- Unified UI rules apply (/docs/docs/roadmap/unified-ui.md#rules): shared shell, tokens and components, one command path, real state only, shared progress and notifications.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job, stream and output buffer has a stated bound and overload behaviour.
- Nothing runs, connects or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Workspace trust and connection grants are enforced in the Rust host (ADR 0068 as approved), never in a frontend.
- Processes start only through `ide-process` with a structured argument list; no shell, no interpolation.
- Untrusted input (engine and CLI output, workspace files, provider replies) is size-, depth- and time-bounded.
- No secret reaches logs, notifications, diagnostics, previews, AI context or shared files.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners, virtual machines or physical machines; never claim a platform that was not exercised. Missing hardware adds a pending verification row and does not block.

## Required automated and manual tests

- Docs build passes.

## Measurable acceptance criteria

- The ledger exists with the re-checked gap table and the baseline; the amendments are applied as approved.

## Required documentation and ADR updates

- Ledger; plan page status; /next-impl/README.md order.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the plan. Load only the skills named here: documentation, performance.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for DS-001 to the ledger /docs/docs/roadmap/docker-services-validation.md: changed files, decisions, requirement-to-evidence trace (R-ids of the plan), measurements with environment, limitations and unverified behaviour.
- Commit as `ds(001): …` and delete this file and its line in the README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: owner approval

The owner approved the plan and ADRs 0067 to 0069 with amendments (/docs/docs/roadmap/docker-services.md#owner-decision-2026-12-11). In this package:

- The ADR index, sidebar, master order and the P4-028, P4-035, P4-036, P4-038, P4-039, P4-041 and P4-043 amendments were applied when the plan was approved (2026-12-11). This package verifies they still match the repository and corrects drift instead of re-applying them.
- Record whether database tooling was approved, because it decides where Stage A runs.
- Baseline measurements include the whole process tree (subprocesses) so later packages can attribute Docker's incremental cost.
