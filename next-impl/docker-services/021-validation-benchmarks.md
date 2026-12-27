# DS-021 — Validation: security, platforms, recovery and benchmarks

**Task identifier:** DS-021. **Queue:** Docker services extension, Stage E. **Priority:** P2.

## Objective

Demonstrate the acceptance criteria with reproducible tests and measurements.

## Relevant architectural context

Plan and gap assessment: /docs/docs/roadmap/docker-services.md. Contracts: /docs/docs/architecture/platform/services.md, ADR 0067, ADR 0068, ADR 0069 (accepted with amendments on 2026-12-11; the amendments bind this package). Owner proposal of 2026-12-11 (requirement ids R2 to R15 in the plan).

## Dependencies and prerequisites

- DS-017 to DS-020 (blocked packages listed with their reason).

## Existing implementation to inspect or reuse

- Extended CI tiers, perf harness

## Functional requirements

- Security suite: permission classes, revocation mid-operation, hostile CLI output, secret leakage, shell metacharacters in names.
- Real Docker and Compose tests on Linux CI; Windows, macOS and WSL on physical machines where available.
- Daemon stop, restart and network loss during watch, stream and operation.
- Benchmarks: incremental start-up, idle CPU and memory with the extension inactive and active, refresh latency, 5,000-resource inventory, log flood.
- Lifecycle cleanup: disable and idle leave no process, thread or open handle.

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

- As listed.

## Measurable acceptance criteria

- Each proposal section 14 criterion traced to evidence or recorded as not met with its reason.

## Required documentation and ADR updates

- Ledger; performance docs.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the plan. Load only the skills named here: security, performance, integration-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for DS-021 to the ledger /docs/docs/roadmap/docker-services-validation.md: changed files, decisions, requirement-to-evidence trace (R-ids of the plan), measurements with environment, limitations and unverified behaviour.
- Commit as `ds(021): …` and delete this file and its line in the README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: owner approval

The owner approved the plan and ADRs 0067 to 0069 with amendments (/docs/docs/roadmap/docker-services.md#owner-decision-2026-12-11). In this package:

- Security suite adds: elevated container options classified as Execute, Compose changes that recreate resources classified as Destroy, endpoint changed outside Sorite withdraws the grant, `DOCKER_*` environment and CLI configuration cannot redirect, confirmation re-validation, AI refused beyond Inspect, revocation drops cached sensitive data.
- Lifecycle: stopping a run configuration leaves pre-existing and independent resources untouched; uncertain outcomes are reconciled.
- Measurements: total process tree including CLI subprocesses, plus daemon-side overhead where attributable (for example the daemon's own CPU while one events stream is open), recorded as advisory.

## Carried over from DS-016 (owner, 2026-12-27)

See /docs/docs/roadmap/docker-services-validation.md#ds-016-owner.

- The limits of an engine's identity on this computer: show what a replaced engine can and cannot do with an approval that was given before.
- Traffic between containers on an engine that has its own network, drivers other than `local` and `bridge`, a public registry, engines on Windows and macOS, Docker Desktop. What cannot be tried stays not verified.
