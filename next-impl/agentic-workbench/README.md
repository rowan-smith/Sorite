# Unified agentic workbench queue (AW-001 to AW-014) — approved; AW-001 to AW-014 done and accepted 2026-12-26; AW-015 built for test builds 2026-12-26, activation open

Requested by the owner on 2026-12-12 ("Proposal: Unified Agentic Workbench"); **approved on 2026-12-12 as recommended**, decisions D1 to D11 included (/docs/docs/roadmap/agentic-workbench.md#owner-decision-2026-12-12). Nothing in this queue starts before its placement in Phase 4 (points marked "AW" in `../phase-4/README.md`). No change to accepted access policies, no extension runtime, no frontend architecture change, no change to running queues.

Plan: /docs/docs/roadmap/agentic-workbench.md. Specification: /docs/docs/architecture/platform/agentic-workbench.md. Assessment: /docs/docs/roadmap/agentic-workbench-assessment.md. ADRs 0080, 0081, 0082 (accepted by the owner at AW-010, 2026-12-19). Builds on the approved agentic operation queue (`../agentic/`, ADRs 0076 and 0077): the AI debugger-control exclusion stays until AG-006 and agentic debugging reaches normal sessions only after AG-012.

## Worker protocol

- Read AGENTS.md, .skills/README.md, this README, the lowest remaining numbered file, and the sections of the plan, specification and assessment it names.
- Work the lowest remaining numbered file whose placement point has been reached. Core first; views natively on the unified shell, coordinated with the native frontend queue owner. Shared core crates are owned by the queue owner of the current phase: agree timing for shared crate changes.
- Evidence goes to /docs/docs/roadmap/agentic-workbench-validation.md (created by AW-001). Commits `workbench(AW-NNN): ...`; delete the package file in the same commit as its code, tests, docs and ledger entry.
- No merges, force pushes, releases or security setting changes. Never fabricate results.
- **Stop for the owner's review after AW-010 and AW-014**, and at AW-012's decision request.
- AI disabled must keep every feature and add no AI overhead; every package that touches a shared path checks this.

## Order

Stage A — generic workbench mechanisms (no AI)

Stage B — conversations, runs and views

Stage C — integration and validation
- 015 Design: chosen instructions and skills in agent runs (STOP; after DS-007)

## Placement (approved, D1)

Inside Phase 4 (see the plan, section 4): AW-001 to AW-003 after P4-001, alongside AG Stage A (P4-010 restores contributed tabs after AW-002); AW-004 to AW-009 after AG-006 is accepted; AW-010 before P4-033; AW-011 and AW-012 after the P4-034 checkpoint with AG Stage C; packaging as `sorite.ai` in EM-011 (amended); AW-013 and AW-014 before P4-040, after AG-019. Phase 4H and Phase 5 receive amendments only. Nothing changes in Phase 3, 036, NF-020 or NF-022.

## Amendment 2026-12-25: agent, skill and capability management

P4-035A runs in the Phase 4 queue after P4-035 and before AW-013. Its management views use the existing workbench; AW-013/014 include their evidence or explicit owner deferral. No change to existing checkpoint order or runtime decision.
