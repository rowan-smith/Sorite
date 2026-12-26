# AG-020 — Design: an agent rebuilds an approved program

**Task identifier:** AG-020. **Queue:** agentic operation. **Priority:** P1. **Checkpoint: stop for the owner. Design only; nothing is enabled by this package.**

## Objective

Owner request of 2026-12-26 (/docs/docs/roadmap/agentic-operation-validation.md#ag-019-owner). Let the work go through: investigation, diagnosis, reviewed change, build, debug, independent verification.

## Relevant architectural context

ADRs 0076, 0077, 0102, 0012, 0062; /docs/docs/roadmap/agentic-operation-security.md; ledger #ag-007, #ag-013, #ag-019-limits.

## The design must

- Reuse the task runner, run configurations, toolchain selection, process supervision and the agent capability registry.
- Bind the permission to one approved configuration, project, execution target and resolved build plan.
- Treat a build as running code: build scripts, dependency resolution and generated code included.
- Tell current, outdated and unverifiable programs apart, and check that a successful build made the intended one before it is debugged.
- Ask again when the configuration, toolchain, commands or scope change.
- Keep workspace trust, writer ownership, revision tracking, cancellation, containment, limits and the audit.
- Return bounded output and diagnostics as evidence, and wake the agent when the build ends rather than have it ask again and again.

## Boundaries

- No shell, no arbitrary task, no automatic installation of dependencies, no standing permission.

## Placement

After DS-007. It blocks no reliability, security or platform work.

## Completion

- A proposed decision record with security amendments and the tests that would be mandatory, and a decision card. Commit `agentic(AG-020): …`; this file stays until the owner has decided.
