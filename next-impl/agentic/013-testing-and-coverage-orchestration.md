# AG-013 — Testing and coverage orchestration

**Task identifier:** AG-013. **Queue:** agentic operation, Stage C. **Priority:** P2.

## Objective

Let agents run approved tests and coverage and read results under a charter.

## Relevant architectural context

Plan: /docs/docs/roadmap/agentic-operation.md. Specification: /docs/docs/architecture/platform/agentic-operation.md. Threat model: /docs/docs/roadmap/agentic-operation-security.md. Owner decision 2026-12-12 (plan section Owner decision, D1 to D12 and security amendments 1 to 7) binds this package. ADR 0076 accepted in principle; ADR 0077 direction accepted in principle; formal acceptance and the access-policy decision at AG-006; agentic debugging in normal sessions only after AG-012. Builds on ADRs 0023, 0026, 0051 to 0054, 0056, 0057, 0063, 0066 and the F-2 amendment of 036.

## Dependencies and prerequisites

- AG-012; Phase 3 026 and 027.

## Existing implementation to inspect or reuse

- Testing and coverage subsystems
- Test providers

## Functional requirements

- tests.run and coverage runs for approved configurations or discovered tests within them; cancel own runs; results and coverage as observed evidence.
- No free-form arguments; test configuration edits only as proposals.
- Carried from AG-009: verification runs. After the person applies a proposal carrying a diagnosis (`sorite.propose_fix`), `tests.run` of the charter's tests is the verification step; its results are observed evidence (`EvidenceKind::Observed`, subsystem `tests`) linked to that proposal and citable in a later diagnosis. Test runs are tasks, so they stayed out of agent sessions in AG-009 (owner decision at AG-006: tasks out until AG-013).

## Architectural and integration requirements

- Agent operation descriptors on existing test commands.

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

- Selector cannot add arguments; person's runs untouched; cleanup ends own runs.

## Completion

Run the checks the CI strategy selects for the changed crates, record commands, outcomes and limitations in the ledger section for this package, update canonical documentation, and delete this file in the same commit (`agentic(AG-013): ...`).
