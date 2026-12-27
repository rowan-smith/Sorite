# DS-014 — Dockerfile and Compose intelligence

**Task identifier:** DS-014. **Queue:** Docker services extension, Stage C. **Priority:** P2.

## Objective

Dockerfile syntax, completion, diagnostics, inspections and quick fixes, Compose validation and reference completion, navigation and templates, through existing language and schema infrastructure.

## Relevant architectural context

Plan and gap assessment: /docs/docs/roadmap/docker-services.md. Contracts: /docs/docs/architecture/platform/services.md, ADR 0067, ADR 0068, ADR 0069 (accepted with amendments on 2026-12-11; the amendments bind this package). Owner proposal of 2026-12-11 (requirement ids R2 to R15 in the plan).

## Dependencies and prerequisites

- DS-010 approved.
- Decision D7.

## Existing implementation to inspect or reuse

- Tier 1 declared adapters (PF-014), schema registry and Compose schema, templates (Phase 3 035)

## Functional requirements

- Dockerfile language mapping and grammar (licence, size and maintenance review first; grammar lives in the Docker crate or package).
- `docker-language-server` declared as a Tier 1 adapter the user installs, for Dockerfile, Compose and Bake; without it, syntax and schema validation still work.
- Navigation: Compose `build.context` and `dockerfile` to files, service references (`depends_on`, `extends`, networks, volumes) to definitions.
- Templates for Dockerfile and Compose as Tier 0 data.

## Architectural and integration requirements

- Nothing Docker-specific in `ide-core`, `ide-contracts` or a frontend crate; Docker logic lives in the Docker package and its provider crate.
- Unified UI rules apply (/docs/docs/roadmap/unified-ui.md#rules): shared shell, tokens and components, one command path, real state only, shared progress and notifications.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job, stream and output buffer has a stated bound and overload behaviour.
- Nothing runs, connects or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- The language server runs only with consent and trust, as every Tier 1 adapter.
- Workspace trust and connection grants are enforced in the Rust host (ADR 0068 as approved), never in a frontend.
- Processes start only through `ide-process` with a structured argument list; no shell, no interpolation.
- Untrusted input (engine and CLI output, workspace files, provider replies) is size-, depth- and time-bounded.
- No secret reaches logs, notifications, diagnostics, previews, AI context or shared files.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners, virtual machines or physical machines; never claim a platform that was not exercised. Missing hardware adds a pending verification row and does not block.

## Required automated and manual tests

- Fixtures for navigation and completion; adapter tests with the real server where installed (extended tier).

## Measurable acceptance criteria

- Compose service reference completion and go-to-definition work on fixtures.

## Required documentation and ADR updates

- Language compatibility matrix row for Dockerfile and Compose.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the plan. Load only the skills named here: languages, security.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for DS-014 to the ledger /docs/docs/roadmap/docker-services-validation.md: changed files, decisions, requirement-to-evidence trace (R-ids of the plan), measurements with environment, limitations and unverified behaviour.
- Commit as `ds(014): …` and delete this file and its line in the README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: owner approval

The owner approved the plan and ADRs 0067 to 0069 with amendments (/docs/docs/roadmap/docker-services.md#owner-decision-2026-12-11). In this package:

- The Dockerfile grammar and `docker-language-server` binding pass the normal dependency, licensing and security review before they are added.

## Amendment 2026-12-27: owner's conditions for Stage C

Binding: /docs/docs/roadmap/docker-services-validation.md#ds-010-owner. For this package: 1, 5 and 9 (it reads and starts nothing). An operation whose outcome is unknown is never repeated by itself, and a real engine on Linux verifies the package.

## Amendment 2026-12-27: from DS-012

A Compose project that builds an image from a private base image is not signed in for that base image (/docs/docs/roadmap/docker-services-validation.md#ds-012-limits). This package reads Dockerfiles: name those images and their registries in the plan, and sign in for them.
