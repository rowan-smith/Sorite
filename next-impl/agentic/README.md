# Agentic operation queue (AG-001 to AG-019) — approved, not started

Requested by the owner on 2026-12-11; **approved on 2026-12-12** with placement option A, decisions D1 to D12 and security amendments 1 to 7 (/docs/docs/roadmap/agentic-operation.md#owner-decision-2026-12-12). Nothing in this queue starts before its placement in Phase 4 (see `../phase-4/README.md`, points marked "AG"). AI control of the debugger stays excluded until the AG-006 access-policy decision, and agentic debugging is not available in normal sessions until AG-011 validation and the owner's acceptance at AG-012; before then, agent debugger access exists only in controlled implementation and test paths that release builds cannot enable.

Plan: /docs/docs/roadmap/agentic-operation.md. Specification: /docs/docs/architecture/platform/agentic-operation.md. Threat model: /docs/docs/roadmap/agentic-operation-security.md. ADR 0076 accepted in principle; ADR 0077 direction accepted in principle (formal decision at AG-006).

## Worker protocol

- Read AGENTS.md, .skills/README.md (skills: ai-integration, security, concurrency-testing, platform-contracts), this README, the lowest remaining numbered file, and the sections of the plan, specification and threat model it names.
- Work the lowest remaining numbered file. Smallest cohesive vertical slice; core first; views natively on the unified shell, coordinated with the native frontend queue owner. The core crates are owned by the Phase 3 queue owner: agree timing for shared crate changes.
- Evidence goes to /docs/docs/roadmap/agentic-operation-validation.md (created by AG-001). Commits `agentic(AG-NNN): ...`; delete the package file in the same commit as its code, tests, docs and ledger entry.
- No merges, force pushes, releases or security setting changes. Never fabricate results.
- **Stop for the owner's review after AG-006, AG-012 and AG-019.** The access rule that admits agent debugger classes changes only at AG-006, and only if ADR 0077 is accepted.
- AI disabled must keep every feature and add no agent overhead; every package that touches a shared path checks this.

## Order

Stage A — sessions and safety infrastructure (no agent debugger access)
- 001 Reconcile the baseline
- 002 Ownership tags and session-addressed debugger operations
- 003 Agent session subsystem and charter contract
- 004 Access integration: charter rule, agent operation descriptors, bypass tests
- 005 Interruption, takeover, revocation and cleanup engine
- 006 Checkpoint A: owner review and policy decision (STOP)

Stage B — agentic debugging
- 007 Launch approved configurations and agent breakpoints
- 008 Execution control, negotiated inspection and read-only disassembly
- 009 Evidence model, prediction comparison, diagnosis and verification
- 010 Native agent session views
- 011 Security review and adversarial validation
- 012 Checkpoint B (STOP)

Stage C — broader orchestration (each after its subsystem exists)
- 013 Testing and coverage
- 014 Profiling, compiler listings and artifact inspection
- 015 Language intelligence, version control and package proposals
- 016 Docker Services (after DS checkpoint C)
- 017 HTTP client
- 018 Database tooling (gated on the database approval)
- 019 Final checkpoint (STOP)

## Placement (approved, D1)

Inside Phase 4, worked by the Phase 4 queue owner: Stages A and B (AG-001 to AG-012) after P4-001 and before P4-026, P4-027, P4-033 and P4-034; AG-013, AG-014, AG-015 and AG-017 after the P4-034 checkpoint; AG-016 after DS-016; AG-018 before P4-040 only if database tooling is approved and P4-029 is complete; AG-019 before P4-040. Gated or optional packages never block approved work: they are deferred with a blocker note, and those unfinished at P4-040 move behind P4-043 with the owner's agreement. Phase 3 036 is unchanged. AG-002 may land earlier in Phase 3 only with the Phase 3 queue owner's agreement, without agent access or a policy change.

Coordination: the native frontend queue owns the shell and shared components (AG-010 builds on them); Docker Services, extension management and unsafe policy keep their own order and ownership (see the plan's reconciliation table). Separately gated and outside this queue: expression and function evaluation (including breakpoint conditions, expression hit conditions and interpolated logpoints), attach, sensitive memory reads, database query execution, external AI adapters, remote targets.
