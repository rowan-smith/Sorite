# AG-009 — Evidence model, prediction comparison, diagnosis and verification

**Task identifier:** AG-009. **Queue:** agentic operation, Stage B. **Priority:** P1.

## Objective

Make observed, predicted and hypothesis evidence first-class, and connect diagnosis to reviewed proposals and verification runs.

## Relevant architectural context

Plan: /docs/docs/roadmap/agentic-operation.md. Specification: /docs/docs/architecture/platform/agentic-operation.md. Threat model: /docs/docs/roadmap/agentic-operation-security.md. ADRs 0076 and 0077 (proposed; bind this package only once accepted). Builds on ADRs 0023, 0026, 0051 to 0054, 0056, 0057, 0063, 0066 and the F-2 amendment of 036.

## Dependencies and prerequisites

- AG-008.

## Existing implementation to inspect or reuse

- ide_core::prediction and debug_snapshot
- Proposals and review
- Testing subsystem (Phase 3 026/027)

## Functional requirements

- Evidence records in the core: Observed (subsystem, resource, generation, time, value hash), Predicted (method, provider, source revision, unknown), Hypothesis (run, turn, cited evidence ids).
- prediction.compare: core-computed per-variable agrees, differs, predicted_unknown, not_observed.
- Diagnosis report: claims citing evidence; unresolved or stale citations marked unsupported.
- Proposals carry the diagnosis; the agent cannot apply them.
- tests.run for approved test configurations or discovered tests within them; results as observed evidence linked to the proposal.

## Architectural and integration requirements

- Evidence types shared with P4-027 and P4-034 rather than duplicated.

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

- Comparison per ecosystem with prediction (fake adapter; real toolchains in extended CI).
- A hypothesis never rendered or stored as observed.
- Stale evidence after resume is marked stale.
- Verification runs refused outside the charter.

## Completion

Run the checks the CI strategy selects for the changed crates, record commands, outcomes and limitations in the ledger section for this package, update canonical documentation, and delete this file in the same commit (`agentic(AG-009): ...`).
