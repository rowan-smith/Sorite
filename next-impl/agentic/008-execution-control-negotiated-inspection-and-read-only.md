# AG-008 — Execution control, negotiated inspection and read-only disassembly

**Task identifier:** AG-008. **Queue:** agentic operation, Stage B. **Priority:** P1.

## Objective

Continue, pause and step agent-owned sessions; read stacks, scopes and variables within budgets; read disassembly.

## Relevant architectural context

Plan: /docs/docs/roadmap/agentic-operation.md. Specification: /docs/docs/architecture/platform/agentic-operation.md. Threat model: /docs/docs/roadmap/agentic-operation-security.md. Owner decision 2026-12-12 (plan section Owner decision, D1 to D12 and security amendments 1 to 7) binds this package. ADR 0076 accepted in principle; ADR 0077 direction accepted in principle; formal acceptance and the access-policy decision at AG-006; agentic debugging in normal sessions only after AG-012. Builds on ADRs 0023, 0026, 0051 to 0054, 0056, 0057, 0063, 0066 and the F-2 amendment of 036.

## Dependencies and prerequisites

- AG-007.

## Existing implementation to inspect or reuse

- AG-002 addressed operations
- Debugger view paging and bounds
- debug_disassemble
- Adapter capability records

## Functional requirements

- debug.execution on agent-owned sessions addressed by session, thread and stop generation; stop budget.
- debug.observe: bounded, paged reads with per-call and total output caps; capability summary per adapter; unsupported requests refused with a reason, never emulated.
- Verified adapter inspection policy: per adapter and version range, the inspection requests and options verified by a named test not to evaluate getters or call functions; unknown adapters, versions and requests refused; unrelated DAP capabilities never treated as guarantees; values needing code are returned unexpanded with requires_function_evaluation (amendment 4).
- debug.observe.user: reads of a person's session only with explicit permission scoped to that session; never control (D7).
- debug.disassembly read-only; no instruction stepping.
- Carried from AG-007: capability entries for `debug.launch`, `debug.setBreakpoint` and `debug.removeBreakpoint` beside this package's operations, registered by the AI host only while an agent session exists, and the run's tool view refreshed on charter approval; the agent's stop reports carry `Ide::agent_stop_cause` (`user_breakpoint`).
- Closed allow-list of DAP requests for the agent path; no evaluate, setVariable, setExpression, writeMemory, readMemory, goto, restartFrame, custom requests.

## Architectural and integration requirements

- Untrusted adapter data framed and bounded before reaching ide-ai.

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

- Enumerate every DAP request the agent path can emit against the allow-list.
- Focus, caret and editors unchanged; stale stop generation refused.
- Getter fixture never evaluated by any allowed request, per verified adapter (fake adapter here; real adapters in extended CI); unknown adapter or version refused.
- Injection corpus through variable values and output events.

## Completion

Run the checks the CI strategy selects for the changed crates, record commands, outcomes and limitations in the ledger section for this package, update canonical documentation, and delete this file in the same commit (`agentic(AG-008): ...`).
