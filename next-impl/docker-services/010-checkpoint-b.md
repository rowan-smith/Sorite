# DS-010 — Checkpoint B: Docker management MVP

**Task identifier:** DS-010. **Queue:** Docker services extension, Stage B. **Priority:** P2. **Checkpoint: stop for owner review.**

## Objective

Review the MVP: local connections, discovery, lifecycle, inspection, logs and terminals.

## Relevant architectural context

Plan and gap assessment: /docs/docs/roadmap/docker-services.md. Contracts: /docs/docs/architecture/platform/services.md, ADR 0067, ADR 0068, ADR 0069 (all **proposed**; use them only as the owner approved or amended them, and stop if they are not approved). Owner proposal of 2026-12-11 (requirement ids R2 to R15 in the plan).

## Dependencies and prerequisites

- DS-007 to DS-009.

## Existing implementation to inspect or reuse

- Checkpoint protocol.

## Functional requirements

- Extended CI on three operating systems with the fake CLI, real engine on Linux; Windows and macOS engines on physical machines where available, else pending rows.
- Measurements: incremental start-up and idle cost, refresh latency, log streaming; security assessment.
- Experimental archives built from the checkpoint commit (run artefacts only).

## Architectural and integration requirements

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

- Full applicable CI.

## Measurable acceptance criteria

- Owner approves Stage B.

## Required documentation and ADR updates

- Ledger checkpoint section.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the plan. Load only the skills named here: documentation, security.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for DS-010 to the ledger /docs/docs/roadmap/docker-services-validation.md: changed files, decisions, requirement-to-evidence trace (R-ids of the plan), measurements with environment, limitations and unverified behaviour.
- Commit as `ds(010): …` and delete this file and its line in the README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
- Apply the checkpoint protocol of /next-impl/README.md and stop until the owner approves.
