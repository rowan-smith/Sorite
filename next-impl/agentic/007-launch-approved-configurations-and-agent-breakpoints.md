# AG-007 — Launch approved configurations and agent breakpoints

**Task identifier:** AG-007. **Queue:** agentic operation, Stage B. **Priority:** P1.

## Objective

Let an agent start approved run or debug configurations and manage its own temporary breakpoints.

## Relevant architectural context

Plan: /docs/docs/roadmap/agentic-operation.md. Specification: /docs/docs/architecture/platform/agentic-operation.md. Threat model: /docs/docs/roadmap/agentic-operation-security.md. ADRs 0076 and 0077 (proposed; bind this package only once accepted). Builds on ADRs 0023, 0026, 0051 to 0054, 0056, 0057, 0063, 0066 and the F-2 amendment of 036.

## Dependencies and prerequisites

- AG-006 with ADR 0077 accepted.

## Existing implementation to inspect or reuse

- start_run_configuration (ADR 0063)
- BreakpointStore and the per-source set computation
- ADR 0066 child sessions

## Functional requirements

- debug.launch: configuration id from the charter, fingerprint and trust re-checked, launched through the person's path with owner AgentSession; no program, argument, environment, folder, port or process id input; compound runs only if every component is chartered.
- Agent breakpoint layer: never persisted; source and function breakpoints with condition, hit count and log message; sent only to agent-owned sessions as the union with the person's breakpoints; refused on lines with a person's breakpoint; stops on a person's breakpoint reported as user_breakpoint.
- The person can remove or disable agent breakpoints; removed ones cannot be re-added in that session (D5).
- Budgets: one live agent session (D4), 16 breakpoints, 10 launches.

## Architectural and integration requirements

- Registry capability entries; handlers call debugger subsystem methods only.

## Performance and resource requirements

- Nothing is created, registered, polled or timed while AI is disabled or no agent session exists; no new start-up work.
- Owner-thread work per agent call is bounded bookkeeping; adapters, processes and network run off the owner thread (F-2).
- Every queue, ledger, audit buffer and output has a stated bound and overload behaviour.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Caller, agent session, generation and class are established by the host, never by request data, model output or protocol messages.
- An agent changes only resources its session owns; cleanup never touches a person-owned breakpoint, session, run, terminal, process or file.
- Changes to code are reviewed proposals only; no unreviewed write.
- Values leaving the computer stay governed by the existing sharing grants, sealed previews and redaction.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners, virtual machines or physical machines; never claim an unexercised platform. Process-tree limits and crash cleanup are recorded per platform (ADR 0064 E-02 status).

## Exclusions and scope boundaries

- No UI automation, simulated input, unrestricted command dispatch, shell, or AI-specific backend.
- No expression or function evaluation, attach, sensitive memory reads, or runtime memory modification for agents.
- No external AI protocol, real external adapter or remote target.

## Required automated and manual tests

- Fingerprint change, untrusted root and budget refusals.
- Person's session alongside: never receives agent breakpoints; person's breakpoints unchanged after every agent operation and cleanup.
- breakpoints.toml byte-identical after an agent session.
- Child sessions inherit owner and budget.

## Completion

Run the checks the CI strategy selects for the changed crates, record commands, outcomes and limitations in the ledger section for this package, update canonical documentation, and delete this file in the same commit (`agentic(AG-007): ...`).
