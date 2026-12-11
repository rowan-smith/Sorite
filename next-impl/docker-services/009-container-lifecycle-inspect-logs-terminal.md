# DS-009 — Container lifecycle, inspection, logs and terminals

**Task identifier:** DS-009. **Queue:** Docker services extension, Stage B. **Priority:** P2.

## Objective

Start, stop, restart, pause, resume and remove containers; inspect configuration and state with redaction; follow logs; open an interactive terminal.

## Relevant architectural context

Plan and gap assessment: /docs/docs/roadmap/docker-services.md. Contracts: /docs/docs/architecture/platform/services.md, ADR 0067, ADR 0068, ADR 0069 (accepted with amendments on 2026-12-11; the amendments bind this package). Owner proposal of 2026-12-11 (requirement ids R2 to R15 in the plan).

## Dependencies and prerequisites

- DS-008.
- DS-003 streams, DS-005 provider terminals.

## Existing implementation to inspect or reuse

- Notifications for operations; provider terminals

## Functional requirements

- Operate actions with progress and cancellation; Destroy (remove, force remove) confirmed natively with what is lost.
- Detail view: configuration, state, mounts, ports, labels, health, environment with values masked by default.
- Logs stream with follow, tail and timestamps.
- Terminal: `docker container exec --interactive --tty` with a shell chosen by probing the container, under Execute.

## Architectural and integration requirements

- Nothing Docker-specific in `ide-core`, `ide-contracts` or a frontend crate; Docker logic lives in the Docker package and its provider crate.
- Unified UI rules apply (/docs/docs/roadmap/unified-ui.md#rules): shared shell, tokens and components, one command path, real state only, shared progress and notifications.

## Performance and resource requirements

- Logs and terminals exist only while open.
- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job, stream and output buffer has a stated bound and overload behaviour.
- Nothing runs, connects or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Environment values, command lines and labels that look like secrets are masked; reveal needs an explicit action and is never logged.
- Workspace trust and connection grants are enforced in the Rust host (ADR 0068 as approved), never in a frontend.
- Processes start only through `ide-process` with a structured argument list; no shell, no interpolation.
- Untrusted input (engine and CLI output, workspace files, provider replies) is size-, depth- and time-bounded.
- No secret reaches logs, notifications, diagnostics, previews, AI context or shared files.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners, virtual machines or physical machines; never claim a platform that was not exercised. Missing hardware adds a pending verification row and does not block.

## Required automated and manual tests

- Fake CLI for every action and failure; real engine on Linux: lifecycle, logs flood, terminal resize and exit.

## Measurable acceptance criteria

- Each proposal 5.1 item works against a real engine on Linux; planted secrets never appear in logs, notifications or diagnostics.

## Required documentation and ADR updates

- Guide: containers.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the plan. Load only the skills named here: integration-testing, security.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for DS-009 to the ledger /docs/docs/roadmap/docker-services-validation.md: changed files, decisions, requirement-to-evidence trace (R-ids of the plan), measurements with environment, limitations and unverified behaviour.
- Commit as `ds(009): …` and delete this file and its line in the README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: owner approval

The owner approved the plan and ADRs 0067 to 0069 with amendments (/docs/docs/roadmap/docker-services.md#owner-decision-2026-12-11). In this package:

- Starting or creating a container with privileged mode, host mounts, devices, added capabilities, host network or process namespaces, or a mounted Docker socket needs Execute and an elevated confirmation.
- Stop, kill and remove report what actually happened; a timed-out or interrupted operation is uncertain and reconciled.
- Logs, labels and inspect output are potentially sensitive (known secrets masked, no guarantee for arbitrary output).
