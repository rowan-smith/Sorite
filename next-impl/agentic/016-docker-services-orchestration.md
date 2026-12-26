# AG-016 — Docker Services orchestration

**Task identifier:** AG-016. **Queue:** agentic operation, Stage C. **Priority:** P3.

**Blocked:** needs the Docker provider (DS-016), which waits for the runtime decision (ADR 0116). **Deferred by the owner on 2026-12-26 until after P4-043**, its prerequisites and its approvals.

## Objective

Lifecycle of services created by agent-launched approved configurations, and bounded reads.

## Relevant architectural context

Plan: /docs/docs/roadmap/agentic-operation.md. Specification: /docs/docs/architecture/platform/agentic-operation.md. Threat model: /docs/docs/roadmap/agentic-operation-security.md. Owner decision 2026-12-12 (plan section Owner decision, D1 to D12 and security amendments 1 to 7) binds this package. ADR 0076 accepted in principle; ADR 0077 direction accepted in principle; formal acceptance and the access-policy decision at AG-006; agentic debugging in normal sessions only after AG-012. Builds on ADRs 0023, 0026, 0051 to 0054, 0056, 0057, 0063, 0066 and the F-2 amendment of 036.

## Dependencies and prerequisites

- AG-012; DS queue through its checkpoint C; ADRs 0067 to 0069.

## Existing implementation to inspect or reuse

- Services contracts and Docker provider

## Functional requirements

- Inventory, state and bounded logs under the Runtime sensitivity grant.
- Start, stop and restart only containers or Compose services created by an agent-owned approved configuration, and only where the ADR 0068 service operation permissions are also granted; cleanup by ownership; never stop or remove shared or pre-existing person's resources (amendment 7).
- Deferred with a blocker note if DS-016 is not complete; never blocks other approved work.

## Architectural and integration requirements

- Permissions enforced by each operation's effects (ADR 0068).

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
- No exec into containers, image or volume removal, registry login or remote endpoints.

## Required automated and manual tests

- Never touches person-owned containers, images, volumes or networks; endpoint change revokes.

## Completion

Run the checks the CI strategy selects for the changed crates, record commands, outcomes and limitations in the ledger section for this package, update canonical documentation, and delete this file in the same commit (`agentic(AG-016): ...`).
