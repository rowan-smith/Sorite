# DS-004 — Service connections and service permission classes

**Task identifier:** DS-004. **Queue:** Docker services extension, Stage A. **Priority:** P2.

## Objective

Implement ADR 0068: host-owned connections with identity, storage, states and targets; the `Service` privilege with Inspect, Operate, Destroy and Execute; grants per installation, connection and target; native consent; revocation that cancels.

## Relevant architectural context

Plan and gap assessment: /docs/docs/roadmap/docker-services.md. Contracts: /docs/docs/architecture/platform/services.md, ADR 0067, ADR 0068, ADR 0069 (accepted with amendments on 2026-12-11; the amendments bind this package). Owner proposal of 2026-12-11 (requirement ids R2 to R15 in the plan).

## Dependencies and prerequisites

- DS-002.
- Phase 3 036 credential store if available; otherwise the existing owner-only secrets file with the migration noted.

## Existing implementation to inspect or reuse

- `ide_core::access`, `Authorization`, epochs (PF-005)
- `ide_extensions` grants and `InstallId` (PF-013)
- `ide_core::targets` (PF-006A) states, epochs and `TestTarget`
- Run configuration secrets (ADR 0063)

## Functional requirements

- `ConnectionId`, connection records in user configuration, declared connection kinds with typed fields, secret references.
- State machine of the specification with retry and backoff; Idle after the grace period.
- `Privilege::Service(ServiceClass)` in `AccessClass`; access check with a connection dimension.
- Native consent per connection listing classes, target and the daemon-privilege statement; grant withdrawal on endpoint, target or kind change and on provider updates without continuity.
- Workspace-suggested connections shown, never applied.
- Remote connection kinds declared but refused with the P4-039 reason until approved.
- Connection manager UI: add, edit, test, connect, disconnect, remove.

## Architectural and integration requirements

- Connections live in the platform host role (ADR 0057).
- Nothing Docker-specific in `ide-core`, `ide-contracts` or a frontend crate; Docker logic lives in the Docker package and its provider crate.
- Unified UI rules apply (/docs/docs/roadmap/unified-ui.md#rules): shared shell, tokens and components, one command path, real state only, shared progress and notifications.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job, stream and output buffer has a stated bound and overload behaviour.
- Nothing runs, connects or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Revocation cancels every call, watch, stream, sampler and terminal of the connection within one owner-thread turn.
- Consent and destructive confirmations are reserved chrome.
- Workspace trust and connection grants are enforced in the Rust host (ADR 0068 as approved), never in a frontend.
- Processes start only through `ide-process` with a structured argument list; no shell, no interpolation.
- Untrusted input (engine and CLI output, workspace files, provider replies) is size-, depth- and time-bounded.
- No secret reaches logs, notifications, diagnostics, previews, AI context or shared files.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners, virtual machines or physical machines; never claim a platform that was not exercised. Missing hardware adds a pending verification row and does not block.

## Required automated and manual tests

- Tests for each class refused without a grant, grant withdrawn mid-stream, changed endpoint, hostile field values, secrets never in records or logs; `TestTarget` disconnection.

## Measurable acceptance criteria

- Every Services call is authorised against a connection grant; a test enumerates the actions and proves none runs without one.

## Required documentation and ADR updates

- Security model page; extensions permissions table; ADR 0068 status.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the plan. Load only the skills named here: security, platform-contracts.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for DS-004 to the ledger /docs/docs/roadmap/docker-services-validation.md: changed files, decisions, requirement-to-evidence trace (R-ids of the plan), measurements with environment, limitations and unverified behaviour.
- Commit as `ds(004): …` and delete this file and its line in the README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: owner approval

The owner approved the plan and ADRs 0067 to 0069 with amendments (/docs/docs/roadmap/docker-services.md#owner-decision-2026-12-11). In this package:

- Classes follow actual effects; an operation may need several; the provider declares effects and the host derives classes from the actual request and refuses mismatches.
- Effective endpoint resolved and compared with the grant before every privileged operation; an outside change withdraws the grant.
- Destructive confirmations bind the exact resources, operation and endpoint and are re-validated immediately before execution.
- Revocation refuses new calls at once, cancels local work and drops sensitive cached data.
- AI callers get Inspect at most; Operate, Destroy and Execute for AI need separate owner approval.
- A connection grant never replaces workspace trust or the network, secret and process permissions.
- Credentials only through the shared credential store (Phase 3 036); no new secrets subsystem.
