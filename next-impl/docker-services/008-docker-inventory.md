# DS-008 — Docker resource discovery and the live tree

**Task identifier:** DS-008. **Queue:** Docker services extension, Stage B. **Priority:** P2.

## Objective

List containers, images, volumes, networks and Compose projects for each connection and keep the tree current from engine events.

## Relevant architectural context

Plan and gap assessment: /docs/docs/roadmap/docker-services.md. Contracts: /docs/docs/architecture/platform/services.md, ADR 0067, ADR 0068, ADR 0069 (accepted with amendments on 2026-12-11; the amendments bind this package). Owner proposal of 2026-12-11 (requirement ids R2 to R15 in the plan).

## Dependencies and prerequisites

- DS-007.

## Existing implementation to inspect or reuse

- Services subsystem (DS-002), fake CLI (DS-007)

## Functional requirements

- Groups and kinds as in the specification's Docker mapping, with status tones (running, paused, exited, unhealthy).
- One `docker events` watch per shown connection mapped to changed node ids; restart with backoff; reconnection resynchronises.
- Filters: text, status, dangling, label facets.
- Large inventories paged: 5,000 images or containers stay responsive.

## Architectural and integration requirements

- Nothing Docker-specific in `ide-core`, `ide-contracts` or a frontend crate; Docker logic lives in the Docker package and its provider crate.
- Unified UI rules apply (/docs/docs/roadmap/unified-ui.md#rules): shared shell, tokens and components, one command path, real state only, shared progress and notifications.

## Performance and resource requirements

- No polling; events only, with a full refresh only on reconnection or overflow.
- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job, stream and output buffer has a stated bound and overload behaviour.
- Nothing runs, connects or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Event and list output bounded per line and per page.
- Workspace trust and connection grants are enforced in the Rust host (ADR 0068 as approved), never in a frontend.
- Processes start only through `ide-process` with a structured argument list; no shell, no interpolation.
- Untrusted input (engine and CLI output, workspace files, provider replies) is size-, depth- and time-bounded.
- No secret reaches logs, notifications, diagnostics, previews, AI context or shared files.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners, virtual machines or physical machines; never claim a platform that was not exercised. Missing hardware adds a pending verification row and does not block.

## Required automated and manual tests

- Fake CLI event scripts (create, die, rename, destroy, burst); real engine churn test on Linux.

## Measurable acceptance criteria

- A container started outside Sorite appears within 1 s of its event (advisory, recorded); 5,000 containers page without blocking the owner thread.

## Required documentation and ADR updates

- Guide: Services window.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the plan. Load only the skills named here: integration-testing, performance.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for DS-008 to the ledger /docs/docs/roadmap/docker-services-validation.md: changed files, decisions, requirement-to-evidence trace (R-ids of the plan), measurements with environment, limitations and unverified behaviour.
- Commit as `ds(008): …` and delete this file and its line in the README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: owner approval

The owner approved the plan and ADRs 0067 to 0069 with amendments (/docs/docs/roadmap/docker-services.md#owner-decision-2026-12-11). In this package:

- One shared event stream per active connection; event floods coalesced; no polling of hidden views; global limits respected; inactive connections released.
