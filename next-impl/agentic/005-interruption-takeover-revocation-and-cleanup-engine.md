# AG-005 — Interruption, takeover, revocation and cleanup engine

**Task identifier:** AG-005. **Queue:** agentic operation, Stage A. **Priority:** P1.

## Objective

Implement the person's controls and the ownership-based cleanup, proven with synthetic agents and the fake debug adapter.

## Relevant architectural context

Plan: /docs/docs/roadmap/agentic-operation.md. Specification: /docs/docs/architecture/platform/agentic-operation.md. Threat model: /docs/docs/roadmap/agentic-operation-security.md. Owner decision 2026-12-12 (plan section Owner decision, D1 to D12 and security amendments 1 to 7) binds this package. ADR 0076 accepted in principle; ADR 0077 direction accepted in principle; formal acceptance and the access-policy decision at AG-006; agentic debugging in normal sessions only after AG-012. Builds on ADRs 0023, 0026, 0051 to 0054, 0056, 0057, 0063, 0066 and the F-2 amendment of 036.

## Dependencies and prerequisites

- AG-004.

## Existing implementation to inspect or reuse

- CancelToken and run cancellation
- AG-002 owner termination
- ADR 0066 child session and language-server hold handling

## Functional requirements

- Interrupt, resume, take over, revoke, end: owner-thread state change and generation bump before the next admission.
- Late results for older generations dropped and recorded.
- Request cancellation distinct from effect cancellation: dispatched operations stay in flight until their outcome is known or reconciled, and the person is shown effects still possible (amendment 5).
- Cleanup in the order of spec 7.2, idempotent, per-step deadlines, forced termination after grace, cleanup report sealed into the audit.
- Takeover: freeze the agent, reconcile each resource's actual subsystem state and in-flight operations, then transfer ownership; no late cleanup or stale operation may touch a resource once takeover has started; temporary breakpoints kept and clearly labelled (D8, amendment 5).
- Where supervisor process-tree limits need Windows job objects (unsafe register E-02, UP-004) and they are not in place, record the limitation; request no new unsafe exception.

## Architectural and integration requirements

- Cleanup runs off the owner thread except bookkeeping.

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

- Cleanup after completion, expiry, revocation, interrupt, adapter crash, debuggee crash; nothing person-owned touched; nothing owned left where the platform allows.
- Interrupt with requests in flight: nothing admitted afterwards; late responses not delivered.
- Takeover: agent loses rights immediately; person can step the session; a cleanup step racing the takeover changes nothing transferred.
- Step dispatched before interrupt: effect reported to the person, not delivered to the agent.
- Repeated cleanup is a no-op; 100 session cycles leak nothing.
- Typing latency while an agent session's adapter stalls (F-2).

## Completion

Run the checks the CI strategy selects for the changed crates, record commands, outcomes and limitations in the ledger section for this package, update canonical documentation, and delete this file in the same commit (`agentic(AG-005): ...`).

## Amendment 2026-12-12: unified agentic workbench (ADRs 0080, 0081, 0082)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-workbench.md#owner-decision-2026-12-12, queue /next-impl/agentic-workbench/). Closing a conversation tab, hiding the Sessions or Agents window, or restoring a layout never triggers interruption, cleanup or revocation. On shutdown, cleanup drains every live agent session and the AI host writes an "interrupted" summary turn to the run's conversation; nothing resumes at the next start.
