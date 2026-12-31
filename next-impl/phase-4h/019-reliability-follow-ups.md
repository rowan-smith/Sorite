# P4H-019 — Reliability follow-ups

**Task identifier:** P4H-019. **Phase:** Phase 4H. **Priority:** P1. Filed on 2026-12-31 from the owner's acceptance of P4H-014 (/docs/docs/roadmap/phase-4h-validation.md#p4h-014-required).

## Objective

Work off what the owner kept open when accepting P4H-014, or carry it on with evidence.

## Functional requirements

- **Windows core memory.** 1.7 to 2.8 MiB more in four hours (/docs/docs/roadmap/phase-4h-validation.md#p4h-014-long). Measure live allocations and the heap as the system sees it in the same session, and tell live memory from what the allocator keeps. Fix a leak; describe retention.
- **Window sessions of hours on Windows and macOS** with the workload of `tools/perf/soak.py --app`, which reads Linux figures only today. A CI job ends after at most six hours: say how long it was.
- **Eight hours on Linux** with both corrections of the window (c0838760, 55dbae1c), the whole workload.
- **Intermittent failures** without an explanation (/docs/docs/roadmap/phase-4h-validation.md#p4h-014-once, backlog P2-8): keep the instruments and assertions; add every later occurrence there.
- **Windows: abrupt end during a paused start.** A program is created paused, put in its job and then let go. Sorite that is killed in between leaves it paused for ever (limitations.md). Find out how long the gap is, how it could be closed without a new system call, and what a new call would need (owner approval, ADR 0064).
- **The long sessions stay** as regression tests: started by hand in CI (`reliability`, `soak_minutes`), described in the testing strategy, and run for the assessment of P4H-017 and before a release.

## Exclusions and scope boundaries

- No new exception for `unsafe` code, no change of the allocator, no longer limits, no weaker assertions.
- Physical machines and loss of power belong to FINAL-000.
- Never claim that memory does not grow, or that all systems are reliable in full.

## Completion

- Ledger section, limitations, testing strategy. Commit as `phase4h(019): …`, delete this file. What is not done stays in this file or moves to a named package.
