# Unified agentic workbench queue (AW-001 to AW-014) — approved, not started

Requested by the owner on 2026-12-12 ("Proposal: Unified Agentic Workbench"); **approved on 2026-12-12 as recommended**, decisions D1 to D11 included (/docs/docs/roadmap/agentic-workbench.md#owner-decision-2026-12-12). Nothing in this queue starts before its placement in Phase 4 (points marked "AW" in `../phase-4/README.md`). No change to accepted access policies, no extension runtime, no frontend architecture change, no change to running queues.

Plan: /docs/docs/roadmap/agentic-workbench.md. Specification: /docs/docs/architecture/platform/agentic-workbench.md. Assessment: /docs/docs/roadmap/agentic-workbench-assessment.md. ADRs 0080, 0081, 0082 (accepted in principle; formal acceptance at AW-010). Builds on the approved agentic operation queue (`../agentic/`, ADRs 0076 and 0077): the AI debugger-control exclusion stays until AG-006 and agentic debugging reaches normal sessions only after AG-012.

## Worker protocol

- Read AGENTS.md, .skills/README.md, this README, the lowest remaining numbered file, and the sections of the plan, specification and assessment it names.
- Work the lowest remaining numbered file whose placement point has been reached. Core first; views natively on the unified shell, coordinated with the native frontend queue owner. Shared core crates are owned by the queue owner of the current phase: agree timing for shared crate changes.
- Evidence goes to /docs/docs/roadmap/agentic-workbench-validation.md (created by AW-001). Commits `workbench(AW-NNN): ...`; delete the package file in the same commit as its code, tests, docs and ledger entry.
- No merges, force pushes, releases or security setting changes. Never fabricate results.
- **Stop for the owner's review after AW-010 and AW-014**, and at AW-012's decision request.
- AI disabled must keep every feature and add no AI overhead; every package that touches a shared path checks this.

## Order

Stage A — generic workbench mechanisms (no AI)
- 001 Reconcile the baseline
- 002 Workspace tab type contract and contributed tabs
- 003 Subject contexts, view badges and structured progress

Stage B — conversations, runs and views
- 004 Sorite AI contributions and lazy activation (before EM-011)
- 005 Conversation store subsystem
- 006 Bounded run set and lifecycle ownership
- 007 Sessions tool window
- 008 Conversation tab
- 009 Agents tool window and NF-020 disposition
- 010 Checkpoint A (STOP)

Stage C — integration and validation
- 011 Engineering integration and provenance
- 012 Concurrency, conflicts and worktree isolation evaluation (decision request)
- 013 Performance and resource validation
- 014 Final checkpoint (STOP)

## Placement (approved, D1)

Inside Phase 4 (see the plan, section 4): AW-001 to AW-003 after P4-001, alongside AG Stage A (P4-010 restores contributed tabs after AW-002); AW-004 to AW-009 after AG-006 is accepted; AW-010 before P4-033; AW-011 and AW-012 after the P4-034 checkpoint with AG Stage C; packaging as `sorite.ai` in EM-011 (amended); AW-013 and AW-014 before P4-040, after AG-019. Phase 4H and Phase 5 receive amendments only. Nothing changes in Phase 3, 036, NF-020 or NF-022.
