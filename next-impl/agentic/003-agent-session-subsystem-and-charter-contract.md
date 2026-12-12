# AG-003 — Agent session subsystem and charter contract

**Task identifier:** AG-003. **Queue:** agentic operation, Stage A. **Priority:** P1.

## Objective

Add the agent session subsystem: charter, lifecycle, generation, budgets, ledger and audit, created lazily on approval.

## Relevant architectural context

Plan: /docs/docs/roadmap/agentic-operation.md. Specification: /docs/docs/architecture/platform/agentic-operation.md. Threat model: /docs/docs/roadmap/agentic-operation-security.md. ADRs 0076 and 0077 (proposed; bind this package only once accepted). Builds on ADRs 0023, 0026, 0051 to 0054, 0056, 0057, 0063, 0066 and the F-2 amendment of 036.

## Dependencies and prerequisites

- AG-002.

## Existing implementation to inspect or reuse

- ide_ai::run run table and AgentLimits
- ide_core::access AuditEntry, Confirmation
- ADR 0063 configuration fingerprints
- ide-contracts wire access types

## Functional requirements

- Charter contract in ide-contracts (roots with epochs, targets, configuration ids with fingerprints, test scope, operation classes, budgets, expiry, purpose) with explicit size limits and no deserialisation path into an approved charter from untrusted input.
- Charter request type an agent may submit; Sorite renders it, the person edits or declines; only the approved version exists, fingerprinted and bound once.
- Lifecycle Requested, Active, Paused, TakenOver, Draining, Closed; generation bumped on every transition.
- IDE-side budgets enforced on admission (spec 4.4), typed results on exhaustion.
- Ledger of owned resources; audit log per spec 4.6 (values excluded by default; sizes and hashes), persisted on close with retention (owner decision D6).
- Automatic revocation on epoch, trust, workspace, configuration fingerprint (that entry only), provider, model or endpoint change, AI disabled, shutdown.
- Invalidation::AgentSession.

## Architectural and integration requirements

- New subsystem, not a field on Ide beyond the allow-list rule; created only on first approval.
- Native charter dialog contract only (fields, fixed first-party chrome); the view is built in AG-010.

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

- Lifecycle table test; generation on every transition; each automatic revocation trigger.
- Budget exhaustion per budget.
- Charter forged from request data is impossible (type-level and decode tests).
- AI disabled: subsystem never created.

## Completion

Run the checks the CI strategy selects for the changed crates, record commands, outcomes and limitations in the ledger section for this package, update canonical documentation, and delete this file in the same commit (`agentic(AG-003): ...`).
