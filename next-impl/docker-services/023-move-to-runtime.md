# DS-023 — Move the Docker provider to the approved extension runtime (conditional)

**Task identifier:** DS-023. **Queue:** Docker services extension, Stage Runtime move. **Priority:** P2.

## Objective

When the owner approves an executable extension runtime, move the Docker provider out of the build into an installable package on that runtime without changing the Services contract.

## Relevant architectural context

Plan and gap assessment: /docs/docs/roadmap/docker-services.md. Contracts: /docs/docs/architecture/platform/services.md, ADR 0067, ADR 0068, ADR 0069 (accepted with amendments on 2026-12-11; the amendments bind this package). Owner proposal of 2026-12-11 (requirement ids R2 to R15 in the plan).

## Dependencies and prerequisites

- **Blocked (owner, 2026-12-26):** Docker stays compiled in unless a separate decision authorises the move.
- The owner's runtime decision after P4-036; without it this package stays queued and is reviewed at Phase 4 final acceptance.

## Existing implementation to inspect or reuse

- ADR 0069 boundary; the approved runtime's host

## Functional requirements

- Same contract, same grants (continuity per ADR 0055), install, uninstall, update.
- Remove the compiled-in crate.

## Architectural and integration requirements

- Nothing Docker-specific in `ide-core`, `ide-contracts` or a frontend crate; Docker logic lives in the Docker package and its provider crate.
- Unified UI rules apply (/docs/docs/roadmap/unified-ui.md#rules): shared shell, tokens and components, one command path, real state only, shared progress and notifications.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job, stream and output buffer has a stated bound and overload behaviour.
- Nothing runs, connects or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Containment rules of the approved runtime apply; engine brokering of ADR 0068 unchanged.
- Workspace trust and connection grants are enforced in the Rust host (ADR 0068 as approved), never in a frontend.
- Processes start only through `ide-process` with a structured argument list; no shell, no interpolation.
- Untrusted input (engine and CLI output, workspace files, provider replies) is size-, depth- and time-bounded.
- No secret reaches logs, notifications, diagnostics, previews, AI context or shared files.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners, virtual machines or physical machines; never claim a platform that was not exercised. Missing hardware adds a pending verification row and does not block.

## Required automated and manual tests

- Full DS-021 suite on the runtime build.

## Measurable acceptance criteria

- Proposal criterion "installed, enabled, disabled and unloaded" fully met.

## Required documentation and ADR updates

- ADR 0069 superseded note; extensions docs.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the plan. Load only the skills named here: platform-contracts, security.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for DS-023 to the ledger /docs/docs/roadmap/docker-services-validation.md: changed files, decisions, requirement-to-evidence trace (R-ids of the plan), measurements with environment, limitations and unverified behaviour.
- Commit as `ds(023): …` and delete this file and its line in the README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: owner approval

The owner approved the plan and ADRs 0067 to 0069 with amendments (/docs/docs/roadmap/docker-services.md#owner-decision-2026-12-11). In this package:

- Keep explicit: until this package is done, do not claim full install and uninstall or runtime containment. The provider keeps the brokered execution interface on the runtime; it is never given arbitrary process or engine access.
