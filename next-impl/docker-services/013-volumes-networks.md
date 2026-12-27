# DS-013 — Volumes and networks

**Task identifier:** DS-013. **Queue:** Docker services extension, Stage C. **Priority:** P3.

## Objective

List, inspect, create and remove volumes and networks, show their relationships with containers, connect and disconnect containers, and identify unused resources.

## Relevant architectural context

Plan and gap assessment: /docs/docs/roadmap/docker-services.md. Contracts: /docs/docs/architecture/platform/services.md, ADR 0067, ADR 0068, ADR 0069 (accepted with amendments on 2026-12-11; the amendments bind this package). Owner proposal of 2026-12-11 (requirement ids R2 to R15 in the plan).

## Dependencies and prerequisites

- DS-010 approved.

## Existing implementation to inspect or reuse

- Services tree and details

## Functional requirements

- Relationship sections in details (which containers use a volume or network).
- Create with typed forms; remove and prune confirmed with the list of what goes.
- Connect and disconnect under Operate.
- Unused filter facet.

## Architectural and integration requirements

- Nothing Docker-specific in `ide-core`, `ide-contracts` or a frontend crate; Docker logic lives in the Docker package and its provider crate.
- Unified UI rules apply (/docs/docs/roadmap/unified-ui.md#rules): shared shell, tokens and components, one command path, real state only, shared progress and notifications.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job, stream and output buffer has a stated bound and overload behaviour.
- Nothing runs, connects or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Prune is Destroy and lists every resource before confirmation.
- Workspace trust and connection grants are enforced in the Rust host (ADR 0068 as approved), never in a frontend.
- Processes start only through `ide-process` with a structured argument list; no shell, no interpolation.
- Untrusted input (engine and CLI output, workspace files, provider replies) is size-, depth- and time-bounded.
- No secret reaches logs, notifications, diagnostics, previews, AI context or shared files.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners, virtual machines or physical machines; never claim a platform that was not exercised. Missing hardware adds a pending verification row and does not block.

## Required automated and manual tests

- Fake CLI and real engine tests.

## Measurable acceptance criteria

- Every proposal 5.4 item works against a real engine on Linux.

## Required documentation and ADR updates

- Guide: volumes and networks.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the plan. Load only the skills named here: integration-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for DS-013 to the ledger /docs/docs/roadmap/docker-services-validation.md: changed files, decisions, requirement-to-evidence trace (R-ids of the plan), measurements with environment, limitations and unverified behaviour.
- Commit as `ds(013): …` and delete this file and its line in the README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-25: found at checkpoint A (DS-006, /docs/docs/roadmap/docker-services-validation.md#ds-006)

- **Actions have no input yet.** Creating a volume or network needs one. Add typed fields to `ServiceAction` in the shared contract, with the same field types and checks as a run type's, and show the values in the confirmation. The first package that needs it builds it; P4-028 uses the same.

## Amendment 2026-12-27: owner's conditions for Stage C

Binding: /docs/docs/roadmap/docker-services-validation.md#ds-010-owner. For this package: 1, 2, 3, 4, 7 and 8. An operation whose outcome is unknown is never repeated by itself, and a real engine on Linux verifies the package.
