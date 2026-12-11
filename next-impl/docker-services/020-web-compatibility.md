# DS-020 — Browser and cloud compatibility proof

**Task identifier:** DS-020. **Queue:** Docker services extension, Stage D. **Priority:** P3.

## Objective

Show, without building a web product, that the Services window needs nothing a browser frontend cannot provide and that no socket or secret reaches a frontend.

## Relevant architectural context

Plan and gap assessment: /docs/docs/roadmap/docker-services.md. Contracts: /docs/docs/architecture/platform/services.md, ADR 0067, ADR 0068, ADR 0069 (all **proposed**; use them only as the owner approved or amended them, and stop if they are not approved). Owner proposal of 2026-12-11 (requirement ids R2 to R15 in the plan).

## Dependencies and prerequisites

- DS-016 approved.

## Existing implementation to inspect or reuse

- Workspace service boundary (NF-008), contract tests

## Functional requirements

- Contract test: every Services message a frontend receives is serialisable data within bounds, with no path, socket, credential or markup.
- Document the Web and Cloud behaviour of the specification against what exists.

## Architectural and integration requirements

- Nothing Docker-specific in `ide-core`, `ide-contracts` or a frontend crate; Docker logic lives in the Docker package and its provider crate.
- Unified UI rules apply (/docs/docs/roadmap/unified-ui.md#rules): shared shell, tokens and components, one command path, real state only, shared progress and notifications.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job, stream and output buffer has a stated bound and overload behaviour.
- Nothing runs, connects or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Host sockets are never exposed to cloud workspaces (documented rule and test on connection kinds).
- Workspace trust and connection grants are enforced in the Rust host (ADR 0068 as approved), never in a frontend.
- Processes start only through `ide-process` with a structured argument list; no shell, no interpolation.
- Untrusted input (engine and CLI output, workspace files, provider replies) is size-, depth- and time-bounded.
- No secret reaches logs, notifications, diagnostics, previews, AI context or shared files.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners, virtual machines or physical machines; never claim a platform that was not exercised. Missing hardware adds a pending verification row and does not block.

## Required automated and manual tests

- Serialisation and redaction contract tests.

## Measurable acceptance criteria

- The contract test passes for every Docker kind and action.

## Required documentation and ADR updates

- Services spec deployment section.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the plan. Load only the skills named here: platform-contracts.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for DS-020 to the ledger /docs/docs/roadmap/docker-services-validation.md: changed files, decisions, requirement-to-evidence trace (R-ids of the plan), measurements with environment, limitations and unverified behaviour.
- Commit as `ds(020): …` and delete this file and its line in the README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
