# DS-017 — Resource statistics

**Task identifier:** DS-017. **Queue:** Docker services extension, Stage D. **Priority:** P3.

## Objective

CPU, memory, network and block I/O statistics for containers and Compose services, only while shown.

## Relevant architectural context

Plan and gap assessment: /docs/docs/roadmap/docker-services.md. Contracts: /docs/docs/architecture/platform/services.md, ADR 0067, ADR 0068, ADR 0069 (accepted with amendments on 2026-12-11; the amendments bind this package). Owner proposal of 2026-12-11 (requirement ids R2 to R15 in the plan).

## Dependencies and prerequisites

- DS-016 approved.

## Existing implementation to inspect or reuse

- Metric series (DS-003)

## Functional requirements

- `docker container stats --format json` for the shown set only; charts and table.
- Sampling stops within one interval of hiding.

## Architectural and integration requirements

- Nothing Docker-specific in `ide-core`, `ide-contracts` or a frontend crate; Docker logic lives in the Docker package and its provider crate.
- Unified UI rules apply (/docs/docs/roadmap/unified-ui.md#rules): shared shell, tokens and components, one command path, real state only, shared progress and notifications.

## Performance and resource requirements

- One stats process per connection with a shown metrics view.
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

- Hidden-view test (zero samplers); real engine sampling test.

## Measurable acceptance criteria

- Idle CPU with no metrics view shown equals the Stage B measurement within noise.

## Required documentation and ADR updates

- Guide: statistics.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the plan. Load only the skills named here: performance.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for DS-017 to the ledger /docs/docs/roadmap/docker-services-validation.md: changed files, decisions, requirement-to-evidence trace (R-ids of the plan), measurements with environment, limitations and unverified behaviour.
- Commit as `ds(017): …` and delete this file and its line in the README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: owner approval

The owner approved the plan and ADRs 0067 to 0069 with amendments (/docs/docs/roadmap/docker-services.md#owner-decision-2026-12-11). In this package:

- Sampling only for shown views; measure the subprocess and attributable daemon-side overhead of statistics.

## Condition (owner, 2026-12-27)

DS-016 is accepted under conditions: do not start before they are met (/docs/docs/roadmap/docker-services-validation.md#ds-016-owner).
