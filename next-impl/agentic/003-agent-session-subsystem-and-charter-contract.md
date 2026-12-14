# AG-003 — Agent session subsystem and charter contract

**Task identifier:** AG-003. **Queue:** agentic operation, Stage A. **Priority:** P1.

## Objective

Add the agent session subsystem: charter, lifecycle, generation, budgets, ledger and audit, created lazily on approval.

## Relevant architectural context

Plan: /docs/docs/roadmap/agentic-operation.md. Specification: /docs/docs/architecture/platform/agentic-operation.md. Threat model: /docs/docs/roadmap/agentic-operation-security.md. Owner decision 2026-12-12 (plan section Owner decision, D1 to D12 and security amendments 1 to 7) binds this package. ADR 0076 accepted in principle; ADR 0077 direction accepted in principle; formal acceptance and the access-policy decision at AG-006; agentic debugging in normal sessions only after AG-012. Builds on ADRs 0023, 0026, 0051 to 0054, 0056, 0057, 0063, 0066 and the F-2 amendment of 036.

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
- IDE-side budgets enforced on admission (spec 4.4), per session and in aggregate across all agent sessions (sessions, child sessions, processes, pending operations, output, audit storage); monotonic elapsed time; refused operations bounded per session and per minute; typed results on exhaustion (D9, amendment 6).
- Ledger of owned resources and an in-flight list of dispatched operations.
- Audit log per spec 4.6: private per-user storage; 30 days and 256 sessions with per-session and aggregate size limits; no runtime values or secrets by default; metadata labelled distinct from runtime evidence; audit write failure pauses the session and is shown (fail closed) (D6, amendment 6).
- No standing or reusable charters (D10).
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
- Caller, charter restrictions, ownership and generation are carried through every nested subsystem call; no existing agent tool (run_task included) is a path around the charter (amendment 3).
- Until AG-012 acceptance, agent debugger access is reachable only from controlled implementation and test paths that release builds cannot enable (amendment 2).
- Values leaving the computer stay governed by the existing sharing grants, sealed previews and redaction.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners, virtual machines or physical machines; never claim an unexercised platform. Process-tree limits and crash cleanup are recorded per platform (ADR 0064 E-02 status).

## Exclusions and scope boundaries

- No UI automation, simulated input, unrestricted command dispatch, shell, or AI-specific backend.
- No expression or function evaluation (including breakpoint conditions, expression hit conditions and interpolated logpoints), attach, sensitive memory reads, or runtime memory modification for agents.
- No implementation before the approved placement (start of Phase 4, after Phase 3 039).
- No external AI protocol, real external adapter or remote target.

## Required automated and manual tests

- Lifecycle table test; generation on every transition; each automatic revocation trigger.
- Budget exhaustion per budget, per session and aggregated across two concurrent agent sessions; a wall-clock jump does not extend expiry.
- Refusal flood ends the session; audit storage full pauses it visibly.
- Charter forged from request data is impossible (type-level and decode tests).
- AI disabled: subsystem never created.

## Completion

Run the checks the CI strategy selects for the changed crates, record commands, outcomes and limitations in the ledger section for this package, update canonical documentation, and delete this file in the same commit (`agentic(AG-003): ...`).

## Amendment 2026-12-12: unified agentic workbench (ADRs 0080, 0081, 0082)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-workbench.md#owner-decision-2026-12-12, queue /next-impl/agentic-workbench/). The agent session attaches to one run of the AI host's bounded run set (ADR 0081 decision 6; AW-006), not to a single global agent run. The run's conversation id is metadata only and never part of the charter, its fingerprint or any access decision. Conversation persistence grants no authority: no charter, grant or token is ever written to the conversation store.
