# DS-015 — Docker run configurations and container tasks

**Task identifier:** DS-015. **Queue:** Docker services extension, Stage C. **Priority:** P2.

## Objective

Dockerfile build and run configurations, Compose service configurations, before-launch container dependencies and container-based task execution.

## Relevant architectural context

Plan and gap assessment: /docs/docs/roadmap/docker-services.md. Contracts: /docs/docs/architecture/platform/services.md, ADR 0067, ADR 0068, ADR 0069 (accepted with amendments on 2026-12-11; the amendments bind this package). Owner proposal of 2026-12-11 (requirement ids R2 to R15 in the plan).

## Dependencies and prerequisites

- DS-011, DS-012.
- DS-005 provider run types.

## Existing implementation to inspect or reuse

- Run configurations (ADR 0063), task runner, compounds

## Functional requirements

- Run types: Dockerfile (build and run with ports, mounts, environment), Compose (services, profiles).
- Before-launch: start a Compose service or container with a readiness rule.
- Container-based task: run a command in a container as a task with its output parsed by the chosen parser.

## Architectural and integration requirements

- Nothing Docker-specific in `ide-core`, `ide-contracts` or a frontend crate; Docker logic lives in the Docker package and its provider crate.
- Unified UI rules apply (/docs/docs/roadmap/unified-ui.md#rules): shared shell, tokens and components, one command path, real state only, shared progress and notifications.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job, stream and output buffer has a stated bound and overload behaviour.
- Nothing runs, connects or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Shared `.sorite/run.toml` never holds a secret; secrets referenced by name.
- Workspace trust and connection grants are enforced in the Rust host (ADR 0068 as approved), never in a frontend.
- Processes start only through `ide-process` with a structured argument list; no shell, no interpolation.
- Untrusted input (engine and CLI output, workspace files, provider replies) is size-, depth- and time-bounded.
- No secret reaches logs, notifications, diagnostics, previews, AI context or shared files.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners, virtual machines or physical machines; never claim a platform that was not exercised. Missing hardware adds a pending verification row and does not block.

## Required automated and manual tests

- Compound with a Compose dependency on a real engine; preview equals what runs.

## Measurable acceptance criteria

- A compound of a Compose database and a local app starts in order and stops only what it owns.

## Required documentation and ADR updates

- Run configuration docs.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the plan. Load only the skills named here: integration-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for DS-015 to the ledger /docs/docs/roadmap/docker-services-validation.md: changed files, decisions, requirement-to-evidence trace (R-ids of the plan), measurements with environment, limitations and unverified behaviour.
- Commit as `ds(015): …` and delete this file and its line in the README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: owner approval

The owner approved the plan and ADRs 0067 to 0069 with amendments (/docs/docs/roadmap/docker-services.md#owner-decision-2026-12-11). In this package:

- Stopping a Sorite run configuration never stops or removes unrelated, independently created or previously running resources.

## Amendment 2026-12-27: owner's conditions for Stage C

Binding: /docs/docs/roadmap/docker-services-validation.md#ds-010-owner. For this package: all. An operation whose outcome is unknown is never repeated by itself, and a real engine on Linux verifies the package.
