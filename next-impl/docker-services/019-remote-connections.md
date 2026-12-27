# DS-019 — Remote connections and multiple execution targets

**Task identifier:** DS-019. **Queue:** Docker services extension, Stage D. **Priority:** P3.

## Objective

Enable SSH contexts, TCP with TLS and engines inside WSL distributions, and connections on non-local execution targets, within the owner's P4-039 decision.

## Relevant architectural context

Plan and gap assessment: /docs/docs/roadmap/docker-services.md. Contracts: /docs/docs/architecture/platform/services.md, ADR 0067, ADR 0068, ADR 0069 (accepted with amendments on 2026-12-11; the amendments bind this package). Owner proposal of 2026-12-11 (requirement ids R2 to R15 in the plan).

## Dependencies and prerequisites

- **Blocked:** ADR 0117 is accepted (2026-12-26), but remote Docker connections stay separately gated (R6). They need the owner's approval of their own.

## Existing implementation to inspect or reuse

- Execution targets (ADR 0057), P4-039 contract

## Functional requirements

- Connection kinds `ssh`, `tcp-tls`, `wsl` as the remote decision allows.
- Host confirmation for SSH; TLS certificates from user-chosen files or the store.
- A connection's target independent of the workspace's target.

## Architectural and integration requirements

- Nothing Docker-specific in `ide-core`, `ide-contracts` or a frontend crate; Docker logic lives in the Docker package and its provider crate.
- Unified UI rules apply (/docs/docs/roadmap/unified-ui.md#rules): shared shell, tokens and components, one command path, real state only, shared progress and notifications.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job, stream and output buffer has a stated bound and overload behaviour.
- Nothing runs, connects or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Remote hosts are explicit and confirmed natively; nothing from a workspace selects a host.
- Workspace trust and connection grants are enforced in the Rust host (ADR 0068 as approved), never in a frontend.
- Processes start only through `ide-process` with a structured argument list; no shell, no interpolation.
- Untrusted input (engine and CLI output, workspace files, provider replies) is size-, depth- and time-bounded.
- No secret reaches logs, notifications, diagnostics, previews, AI context or shared files.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners, virtual machines or physical machines; never claim a platform that was not exercised. Missing hardware adds a pending verification row and does not block.

## Required automated and manual tests

- `TestTarget` latency and disconnection; real SSH engine in the extended tier if available.

## Measurable acceptance criteria

- A remote engine is managed from a local workspace and the reverse, within the approved scope.

## Required documentation and ADR updates

- Guide: remote Docker connections.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the plan. Load only the skills named here: security, integration-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for DS-019 to the ledger /docs/docs/roadmap/docker-services-validation.md: changed files, decisions, requirement-to-evidence trace (R-ids of the plan), measurements with environment, limitations and unverified behaviour.
- Commit as `ds(019): …` and delete this file and its line in the README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: owner approval

The owner approved the plan and ADRs 0067 to 0069 with amendments (/docs/docs/roadmap/docker-services.md#owner-decision-2026-12-11). In this package:

- Gated by the owner's P4-039 decision. If that decision is still open, defer with a blocker note and continue; never block Phase 4.

## Carried over from DS-016 (owner, 2026-12-27)

See /docs/docs/roadmap/docker-services-validation.md#ds-016-owner.

- An engine is known by its address and the id that it gives itself. Find an identity that a program in its place cannot copy, or keep sensitive operations refused after a change.
