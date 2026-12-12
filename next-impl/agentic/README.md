# Agentic operation queue (AG-001 to AG-019) — proposed, not started

Requested by the owner on 2026-12-11; prepared for review. **Not approved and not started.** Nothing in this queue runs until the owner approves the plan and its placement (/docs/docs/roadmap/agentic-operation.md, decision D1). AI control of the debugger stays excluded until the AG-006 checkpoint accepts ADR 0077.

Plan: /docs/docs/roadmap/agentic-operation.md. Specification: /docs/docs/architecture/platform/agentic-operation.md. Threat model: /docs/docs/roadmap/agentic-operation-security.md. ADRs 0076 and 0077 (proposed).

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

## Placement (proposed, decision D1)

Option A: Stage A and B at the start of Phase 4, after Phase 3 039 and before P4-026, P4-027, P4-033 and P4-034. Phase 3 036 is not expanded. Separately gated and outside this queue: expression and function evaluation, attach, sensitive memory reads, database query execution, external AI adapters, remote targets.
