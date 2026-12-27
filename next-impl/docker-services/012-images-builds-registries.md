# DS-012 — Images, builds and registries

**Task identifier:** DS-012. **Queue:** Docker services extension, Stage C. **Priority:** P2.

## Objective

List and inspect images and layers, build from Dockerfiles with progress, tag, pull and push, and manage registry connections with the platform credential store.

## Relevant architectural context

Plan and gap assessment: /docs/docs/roadmap/docker-services.md. Contracts: /docs/docs/architecture/platform/services.md, ADR 0067, ADR 0068, ADR 0069 (accepted with amendments on 2026-12-11; the amendments bind this package). Owner proposal of 2026-12-11 (requirement ids R2 to R15 in the plan).

## Dependencies and prerequisites

- DS-010 approved.
- Phase 3 036 credential store.

## Existing implementation to inspect or reuse

- Credential store (036), outbound network consent (PF-012)

## Functional requirements

- Image detail with layers and history.
- Build with structured progress into a stream; cancellation stops the build.
- Pull and push with network consent naming the registry host.
- Registry connections; credentials from the platform store passed for one call; Docker credential helpers respected and never read by Sorite.

## Architectural and integration requirements

- Nothing Docker-specific in `ide-core`, `ide-contracts` or a frontend crate; Docker logic lives in the Docker package and its provider crate.
- Unified UI rules apply (/docs/docs/roadmap/unified-ui.md#rules): shared shell, tokens and components, one command path, real state only, shared progress and notifications.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job, stream and output buffer has a stated bound and overload behaviour.
- Nothing runs, connects or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Credentials never on an argument list or in output; `--password-stdin` or helpers only.
- Workspace trust and connection grants are enforced in the Rust host (ADR 0068 as approved), never in a frontend.
- Processes start only through `ide-process` with a structured argument list; no shell, no interpolation.
- Untrusted input (engine and CLI output, workspace files, provider replies) is size-, depth- and time-bounded.
- No secret reaches logs, notifications, diagnostics, previews, AI context or shared files.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners, virtual machines or physical machines; never claim a platform that was not exercised. Missing hardware adds a pending verification row and does not block.

## Required automated and manual tests

- Private registry (local registry container) in the extended tier; planted credential never logged.

## Measurable acceptance criteria

- Build, tag, push and pull round-trip against a local registry on Linux.

## Required documentation and ADR updates

- Guide: images and registries.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the plan. Load only the skills named here: integration-testing, security.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for DS-012 to the ledger /docs/docs/roadmap/docker-services-validation.md: changed files, decisions, requirement-to-evidence trace (R-ids of the plan), measurements with environment, limitations and unverified behaviour.
- Commit as `ds(012): …` and delete this file and its line in the README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: owner approval

The owner approved the plan and ADRs 0067 to 0069 with amendments (/docs/docs/roadmap/docker-services.md#owner-decision-2026-12-11). In this package:

- Reuse the shared credential store and Docker's credential helpers; no separate secrets subsystem; credentials never on an argument list.
- Build output and image metadata are potentially sensitive.

## Amendment 2026-12-25: found at checkpoint A (DS-006, /docs/docs/roadmap/docker-services-validation.md#ds-006)

- **Actions have no input yet.** A tag or a pull by name needs one. Add typed fields to `ServiceAction` in the shared contract, with the same field types and checks as a run type's, and show the values in the confirmation. The first package that needs it builds it; P4-028 uses the same.
- Credential helpers are programs outside the CLI's folder and are not on the `PATH` a call gets; see the same amendment in DS-007.

## Amendment 2026-12-27: owner's conditions for Stage C

Binding: /docs/docs/roadmap/docker-services-validation.md#ds-010-owner. For this package: 1, 2, 3, 6, 7, 8 and 9. An operation whose outcome is unknown is never repeated by itself, and a real engine on Linux verifies the package.
