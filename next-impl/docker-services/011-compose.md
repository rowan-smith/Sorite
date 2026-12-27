# DS-011 — Compose projects and services

**Task identifier:** DS-011. **Queue:** Docker services extension, Stage C. **Priority:** P2.

## Objective

Discover Compose files in trusted workspaces and manage projects and services using Docker Compose's own semantics.

## Relevant architectural context

Plan and gap assessment: /docs/docs/roadmap/docker-services.md. Contracts: /docs/docs/architecture/platform/services.md, ADR 0067, ADR 0068, ADR 0069 (accepted with amendments on 2026-12-11; the amendments bind this package). Owner proposal of 2026-12-11 (requirement ids R2 to R15 in the plan).

## Dependencies and prerequisites

- DS-010 approved.

## Existing implementation to inspect or reuse

- Compose schema (`ide-schemas`), workspace file index, provider run types (DS-005)

## Functional requirements

- Discovery of `compose.yaml` and the other standard names by a bounded name check; a file's project is resolved by `docker compose config --format json` (no second interpreter).
- Profiles, environment files and override files chosen per project and stored privately.
- Project and service nodes; up, stop, restart, rebuild, scale and per-instance actions; combined and per-service logs.
- Running containers matched to projects by Compose labels.

## Architectural and integration requirements

- Nothing Docker-specific in `ide-core`, `ide-contracts` or a frontend crate; Docker logic lives in the Docker package and its provider crate.
- Unified UI rules apply (/docs/docs/roadmap/unified-ui.md#rules): shared shell, tokens and components, one command path, real state only, shared progress and notifications.

## Performance and resource requirements

- `config` results cached per file content hash.
- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job, stream and output buffer has a stated bound and overload behaviour.
- Nothing runs, connects or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Reading or running a workspace Compose file needs execution trust for that root plus Execute (up, build) or Inspect (config).
- Workspace trust and connection grants are enforced in the Rust host (ADR 0068 as approved), never in a frontend.
- Processes start only through `ide-process` with a structured argument list; no shell, no interpolation.
- Untrusted input (engine and CLI output, workspace files, provider replies) is size-, depth- and time-bounded.
- No secret reaches logs, notifications, diagnostics, previews, AI context or shared files.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners, virtual machines or physical machines; never claim a platform that was not exercised. Missing hardware adds a pending verification row and does not block.

## Required automated and manual tests

- Fixtures with profiles, env files and overrides; fake CLI and real engine on Linux; two-service fixture starts, reports readiness, streams logs and stops leaving no containers (from P4-038).

## Measurable acceptance criteria

- The P4-038 two-service acceptance passes against a real engine.

## Required documentation and ADR updates

- Guide: Compose.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the plan. Load only the skills named here: integration-testing, security.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for DS-011 to the ledger /docs/docs/roadmap/docker-services-validation.md: changed files, decisions, requirement-to-evidence trace (R-ids of the plan), measurements with environment, limitations and unverified behaviour.
- Commit as `ds(011): …` and delete this file and its line in the README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: owner approval

The owner approved the plan and ADRs 0067 to 0069 with amendments (/docs/docs/roadmap/docker-services.md#owner-decision-2026-12-11). In this package:

- Docker Compose is the only interpreter. Resolved configurations are cached against every input (all files, overrides, environment files, profiles, included files, execution context and endpoint) and stored only after redaction.
- Effects are derived from the resolved configuration: a change that removes or recreates resources needs Destroy; elevated service options need Execute with an elevated confirmation.
- Stopping or taking down from Sorite affects only the project and services the person chose, and a run configuration only what it created.

## Amendment 2026-12-27: owner's conditions for Stage C

Binding: /docs/docs/roadmap/docker-services-validation.md#ds-010-owner. For this package: 1, 2, 3, 4, 5, 6, 7, 8 and 9. An operation whose outcome is unknown is never repeated by itself, and a real engine on Linux verifies the package.
