# DS-006 — Checkpoint A: Services foundations

**Task identifier:** DS-006. **Queue:** Docker services extension, Stage A. **Priority:** P2. **Checkpoint: stop for owner review.**

## Objective

Review Stage A against the plan and the baseline before any Docker code is written.

## Relevant architectural context

Plan and gap assessment: /docs/docs/roadmap/docker-services.md. Contracts: /docs/docs/architecture/platform/services.md, ADR 0067, ADR 0068, ADR 0069 (accepted with amendments on 2026-12-11; the amendments bind this package). Owner proposal of 2026-12-11 (requirement ids R2 to R15 in the plan).

## Dependencies and prerequisites

- DS-002 to DS-005.

## Existing implementation to inspect or reuse

- The ledger and the checkpoint protocol of /next-impl/README.md.

## Functional requirements

- Review the contracts for Docker-free wording and second-consumer fit (database connections).
- Extended CI on Linux, macOS and Windows; security assessment of the new privilege and consent; measurements against the DS-001 baseline.
- Offer the Services contract and the synthetic provider to P4-036 as a measured workload (ADR 0069 rule 6).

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

- Full applicable CI and extended tier.

## Measurable acceptance criteria

- Owner approves Stage A; open findings listed.

## Required documentation and ADR updates

- Ledger checkpoint section.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the plan. Load only the skills named here: documentation, security.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for DS-006 to the ledger /docs/docs/roadmap/docker-services-validation.md: changed files, decisions, requirement-to-evidence trace (R-ids of the plan), measurements with environment, limitations and unverified behaviour.
- Commit as `ds(006): …` and delete this file and its line in the README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
- Apply the checkpoint protocol of /next-impl/README.md and stop until the owner approves.

## Amendment 2026-12-11: owner approval

The owner approved the plan and ADRs 0067 to 0069 with amendments (/docs/docs/roadmap/docker-services.md#owner-decision-2026-12-11). In this package:

- Review the effect classification, endpoint integrity, cancellation semantics and global limits against the owner's amendments; confirm the database reuse path with P4-028's owner.
