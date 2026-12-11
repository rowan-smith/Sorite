# DS-005 — Provider terminals and provider run-configuration types

**Task identifier:** DS-005. **Queue:** Docker services extension, Stage A. **Priority:** P2.

## Objective

Give providers the two execution hooks Docker needs, generically: a terminal whose program a provider supplies under a connection's Execute grant, and run-configuration and task types contributed by a provider rather than a language.

## Relevant architectural context

Plan and gap assessment: /docs/docs/roadmap/docker-services.md. Contracts: /docs/docs/architecture/platform/services.md, ADR 0067, ADR 0068, ADR 0069 (accepted with amendments on 2026-12-11; the amendments bind this package). Owner proposal of 2026-12-11 (requirement ids R2 to R15 in the plan).

## Dependencies and prerequisites

- DS-004.
- Phase 3 018 (run configurations) and 019 (debugger) delivered.

## Existing implementation to inspect or reuse

- `ide_core::terminals` (`open_terminal_in` runs the user's shell in a trusted root only)
- `ide-terminal` `TerminalSpec`
- `run_configs`, `run_sessions` (ADR 0063), task runner

## Functional requirements

- Provider terminal: argv from the provider, resolved program through the toolchain service, attributed tab title, killed on revocation; no shell unless the provider names the shell inside the container.
- Run-configuration types declared by a provider with typed fields, validation at edit and run time, preview with secrets masked, readiness rules, and components that run as tasks through the shared runner.
- "Before launch" dependency on a Services operation (for example start a Compose service) with a readiness rule.

## Architectural and integration requirements

- No second process runner; all of it goes through the task runner and `ide-process`.
- Nothing Docker-specific in `ide-core`, `ide-contracts` or a frontend crate; Docker logic lives in the Docker package and its provider crate.
- Unified UI rules apply (/docs/docs/roadmap/unified-ui.md#rules): shared shell, tokens and components, one command path, real state only, shared progress and notifications.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job, stream and output buffer has a stated bound and overload behaviour.
- Nothing runs, connects or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Provider terminals and run types need the connection's Execute grant and, when they read workspace files, execution trust for that root.
- Workspace trust and connection grants are enforced in the Rust host (ADR 0068 as approved), never in a frontend.
- Processes start only through `ide-process` with a structured argument list; no shell, no interpolation.
- Untrusted input (engine and CLI output, workspace files, provider replies) is size-, depth- and time-bounded.
- No secret reaches logs, notifications, diagnostics, previews, AI context or shared files.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners, virtual machines or physical machines; never claim a platform that was not exercised. Missing hardware adds a pending verification row and does not block.

## Required automated and manual tests

- Tests with the synthetic provider: terminal argv, revocation kills it, run type validation, before-launch failure cancels dependants.

## Measurable acceptance criteria

- A provider-type compound (synthetic) starts, reports readiness and stops only what it owns.

## Required documentation and ADR updates

- Tasks and run configuration docs; ADR 0063 consequence note.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the plan. Load only the skills named here: platform-contracts, testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for DS-005 to the ledger /docs/docs/roadmap/docker-services-validation.md: changed files, decisions, requirement-to-evidence trace (R-ids of the plan), measurements with environment, limitations and unverified behaviour.
- Commit as `ds(005): …` and delete this file and its line in the README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: owner approval

The owner approved the plan and ADRs 0067 to 0069 with amendments (/docs/docs/roadmap/docker-services.md#owner-decision-2026-12-11). In this package:

- The brokered execution interface (`ExecRequest`, host pins the endpoint, clean environment, toolchain-resolved program, effect check) is built here and is the only way a provider runs a command.
- Provider run types record what each run created; stopping the run stops or removes only those resources, never pre-existing or independently created ones.
