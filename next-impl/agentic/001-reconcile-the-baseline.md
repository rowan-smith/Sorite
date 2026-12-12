# AG-001 — Reconcile the baseline

**Task identifier:** AG-001. **Queue:** agentic operation, Stage A. **Priority:** P1.

## Objective

Verify the plan against the code as it is when the queue starts, and create the ledger.

## Relevant architectural context

Plan: /docs/docs/roadmap/agentic-operation.md. Specification: /docs/docs/architecture/platform/agentic-operation.md. Threat model: /docs/docs/roadmap/agentic-operation-security.md. Owner decision 2026-12-12 (plan section Owner decision, D1 to D12 and security amendments 1 to 7) binds this package. ADR 0076 accepted in principle; ADR 0077 direction accepted in principle; formal acceptance and the access-policy decision at AG-006; agentic debugging in normal sessions only after AG-012. Builds on ADRs 0023, 0026, 0051 to 0054, 0056, 0057, 0063, 0066 and the F-2 amendment of 036.

## Dependencies and prerequisites

- Phase 3 039 accepted by the owner and P4-001 complete (placement option A, approved 2026-12-12).

## Existing implementation to inspect or reuse

- ide-core access.rs (caller_rule), debug.rs, breakpoints.rs, run_configs.rs, run_sessions.rs, testing.rs, prediction.rs, artifacts.rs, ai_session.rs, ai_interop.rs
- ide-ai run.rs, agent.rs, interop
- ide-process Owner and supervisor
- 036 outcome: model picker, credential store, AI tool window, registry tools

## Functional requirements

- Re-check every row of spec section 3 and plan section 2; correct the spec where the code moved.
- Inventory every focused-session debugger method, every DAP request the debugger can send, and every command and capability an agent can reach today.
- Create /docs/docs/roadmap/agentic-operation-validation.md with a baseline section (idle memory, threads, typing latency with AI disabled and enabled, PF-016 set).
- List subsystem dependencies for Stage C rows and mark which exist.
- Inventory every existing agent tool and path (run_task, interop seam, workflows) that could reach execution, the debugger or a subsystem write, for the AG-004 alternative-path tests.
- Record which debug adapters and versions are in CI, as the starting list for the verified adapter inspection policy (amendment 4).

## Architectural and integration requirements

- No behaviour change in this package.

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

- The existing deny test for agent DebuggerControl still passes.
- Baseline measurements recorded with environment.

## Completion

Run the checks the CI strategy selects for the changed crates, record commands, outcomes and limitations in the ledger section for this package, update canonical documentation, and delete this file in the same commit (`agentic(AG-001): ...`).
