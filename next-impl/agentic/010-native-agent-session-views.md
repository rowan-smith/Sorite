# AG-010 — Native agent session views

**Task identifier:** AG-010. **Queue:** agentic operation, Stage B. **Priority:** P1.

## Objective

Build the person's controls and views natively on the unified shell.

## Relevant architectural context

Plan: /docs/docs/roadmap/agentic-operation.md. Specification: /docs/docs/architecture/platform/agentic-operation.md. Threat model: /docs/docs/roadmap/agentic-operation-security.md. ADRs 0076 and 0077 (proposed; bind this package only once accepted). Builds on ADRs 0023, 0026, 0051 to 0054, 0056, 0057, 0063, 0066 and the F-2 amendment of 036.

## Dependencies and prerequisites

- AG-009; NF unified shell, Debugger workspace and AI tool window (coordinate with the NF queue owner).

## Existing implementation to inspect or reuse

- Unified UI tokens, components and registries
- AI right tool window (U11)
- Native Debugger views
- Notification service

## Functional requirements

- Charter dialog in fixed first-party chrome: every field editable, defaults minimal, request text framed as from the agent.
- Always-visible agent session indicator with interrupt, takeover and end; keyboard reachable; not obscurable by agent output.
- Agent breakpoints drawn distinctly (token role and icon, accessible name naming the session) and grouped in the Breakpoints view.
- Agent-owned sessions labelled in the Debug sessions list.
- Audit view and JSON export; evidence rendered by kind (observed, predicted, hypothesis), never by colour alone.

## Architectural and integration requirements

- One command path; views render core state only; WebView workbench not extended.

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

- Native UI tests for dialog, interrupt, takeover, breakpoint rendering and audit; screenshots dark and light; accessibility names checked.

## Completion

Run the checks the CI strategy selects for the changed crates, record commands, outcomes and limitations in the ledger section for this package, update canonical documentation, and delete this file in the same commit (`agentic(AG-010): ...`).
