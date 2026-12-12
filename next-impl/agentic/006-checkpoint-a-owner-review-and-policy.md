# AG-006 — Checkpoint A: owner review and policy decision

**Task identifier:** AG-006. **Queue:** agentic operation, Stage A. **Priority:** P1.

## Objective

Stop for the owner's review of Stage A and the decision on ADR 0077.

## Relevant architectural context

Plan: /docs/docs/roadmap/agentic-operation.md. Specification: /docs/docs/architecture/platform/agentic-operation.md. Threat model: /docs/docs/roadmap/agentic-operation-security.md. ADRs 0076 and 0077 (proposed; bind this package only once accepted). Builds on ADRs 0023, 0026, 0051 to 0054, 0056, 0057, 0063, 0066 and the F-2 amendment of 036.

## Dependencies and prerequisites

- AG-001 to AG-005 complete with green extended CI.

## Existing implementation to inspect or reuse

- Validation ledger
- Security assessment mandatory test list

## Functional requirements

- Record evidence against every mandatory test in the security assessment that Stage A covers, measurements against the baseline, and open findings.
- Ask the owner to accept, amend or reject ADRs 0076 and 0077.
- Only if ADR 0077 is accepted: change caller_rule to admit the agent debugger classes through AllowCharter, update the deny test into the new decision table, and in the same commit update ADRs 0026, 0056 (status notes), the AI platform and debugging architecture pages, the 036 amendment text, NF-020 and P4-026 wording, and the backlog row.
- If rejected: keep the exclusion; Stage A stays as infrastructure for Stage C non-debugger classes only.

## Architectural and integration requirements

- No Stage B work before the owner's decision.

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

- Extended CI green on three operating systems; results recorded.

## Completion

Run the checks the CI strategy selects for the changed crates, record commands, outcomes and limitations in the ledger section for this package, update canonical documentation, and delete this file in the same commit (`agentic(AG-006): ...`).
