# AG-020 — An agent rebuilds an approved program (Rust first, test builds only)

**Task identifier:** AG-020. **Queue:** agentic operation. **Priority:** P1. **Checkpoint: stop for the owner before activation in product builds.**

## Objective

Build what [ADR 0118](/docs/docs/adr/0118-agent-builds-of-an-approved-program.md) describes, accepted by the owner on 2026-12-26 (/docs/docs/roadmap/agentic-operation-validation.md#ag-020-owner).

## Scope

- Sections 1 to 8 of the ADR for Cargo. No other provider.
- Security amendments 8 to 14 of ADR 0076, for agent test runs as well (10 and 11).
- Five builds for each approval by default, one agent build at a time over all sessions.

## Requirements of the owner

- Build scripts, procedural macros, compiler wrappers, local dependencies and generated code are treated as code that can run.
- The plan's fingerprint covers the identity of the executables, the configuration that applies, the build definitions of local dependencies too, and changes to executable inputs of the build.
- The race between checking a plan and starting its process is addressed.
- Cargo's offline resolution is told apart from real network isolation, in the interface and the documents.
- An outdated or unverifiable program never counts as verification of a reviewed fix.
- The existing supervisor, task runner, evidence records and waiting are reused.
- Tests with real Cargo workspaces: build scripts, procedural macros, local dependencies, changed build definitions, interrupted builds.

## Boundaries

- No shell, no arbitrary task, no automatic installation of dependencies, no standing permission.
- The class exists in test builds only, until the mandatory tests 19 to 30, an independent review and a separate decision of the owner.

## Completion

- Ledger section #ag-020 with a trace of each requirement, commit `agentic(AG-020): …`, a decision card about activation. This file stays until that decision.

## State

Built on 2026-12-26 for test builds. Open: the gaps named in the ledger (/docs/docs/roadmap/agentic-operation-validation.md#ag-020-built), the independent review with P4-041, and the owner's decision to turn it on.
