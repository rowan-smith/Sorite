# AG-002 — Ownership tags and session-addressed debugger operations

**Task identifier:** AG-002. **Queue:** agentic operation, Stage A. **Priority:** P1.

## Objective

Give debug sessions, supervisor process trees, runs and temporary files an owner, and give every debugger operation a session-addressed form that never moves the person's focus. No agent exposure.

## Relevant architectural context

Plan: /docs/docs/roadmap/agentic-operation.md. Specification: /docs/docs/architecture/platform/agentic-operation.md. Threat model: /docs/docs/roadmap/agentic-operation-security.md. Owner decision 2026-12-12 (plan section Owner decision, D1 to D12 and security amendments 1 to 7) binds this package. ADR 0076 accepted in principle; ADR 0077 direction accepted in principle; formal acceptance and the access-policy decision at AG-006; agentic debugging in normal sessions only after AG-012. Builds on ADRs 0023, 0026, 0051 to 0054, 0056, 0057, 0063, 0066 and the F-2 amendment of 036.

## Dependencies and prerequisites

- AG-001.
- May land earlier, during Phase 3, only with the Phase 3 queue owner's agreement on timing, and then without any agent access or security policy change (D1).

## Existing implementation to inspect or reuse

- ide_core::debug focused-session methods
- BreakpointStore
- ide-process Owner
- run_sessions

## Functional requirements

- Owner enum (Person default; AgentSession(id) later) on debug sessions and their children, supervisor process trees, test runs and captures; children inherit the parent's owner.
- Session-addressed variants of continue, pause, step over, step into, step out, stack, scopes, variables, loaded sources, disassembly and stop, taking (session, thread, stop generation); the person's commands call them with the focused session.
- A stop generation per session, bumped on every stop and resume.
- A 'no focus effects' call option: no focus change, editor open, scroll, caret move or frame or thread selection in the person's view.
- Termination by owner: stop every resource of an owner, never by process id or name.

## Architectural and integration requirements

- Subsystem rules (ADR 0054); invalidations unchanged except where state is new.
- Behaviour-preserving for the person: existing debugger tests pass unchanged.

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

- Existing debugger, breakpoint and run configuration tests unchanged and green.
- Two sessions: an addressed step on the unfocused one leaves focus, caret and editors unchanged.
- Stale stop generation refused with a typed error.
- Owner termination ends exactly the owner's tree with a person's process alongside.

## Completion

Run the checks the CI strategy selects for the changed crates, record commands, outcomes and limitations in the ledger section for this package, update canonical documentation, and delete this file in the same commit (`agentic(AG-002): ...`).

## Amendment 2026-12-18 (AG-001 findings)

- `ide_process::Owner` is a struct `{ workspace, provider, operation }`, not an enum. The person-or-agent-session ownership tag is new and sits beside it; do not overload `provider` or `operation` with agent identity.
- Already addressed by id: `debug_focus`, `debug_stop_session`, `debug_session_by_id`, `debug_exception_filters`. Everything else acts on the focused session through `with_session`; the inventory is in /docs/docs/roadmap/agentic-operation-validation.md#ag-001-debugger.
