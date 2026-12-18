---
name: architecture
description: Design or change subsystem boundaries, interfaces and architectural decisions.
---
# architecture

- Read current architecture, requirements, ADRs and relevant implementation before proposing changes. Identify constraints and distinguish facts from assumptions.
- Compare viable alternatives against latency, memory, correctness, security, complexity and maintainability. Prefer a shared language-independent core and lazy language modules; avoid premature framework, process or runtime decisions.
- Define ownership, dependency direction, interface contracts, state lifecycle, cancellation, error handling and trust boundaries. Use a small Mermaid component or sequence diagram when useful.
- Prefer the smallest functional vertical slice. Identify migration and rollback paths; do not introduce abstractions without demonstrated need.
- Record significant decisions as proposed ADRs under /docs/docs/adr/ with context, options, trade-offs, evidence and status. Do not mark decisions accepted without approval.
- Provide validation criteria and identify remaining risks; use the performance and security skills where relevant.
- Platform work: read /docs/docs/architecture/platform/overview.md and the page for the area, /docs/docs/roadmap/phase-3a.md and the platform-contracts skill. Check each ADR's status first: 0050 to 0054 and 0058 are accepted with owner clarifications that are part of the decision; 0055 to 0057 are approved in direction with formal acceptance at the 013E checkpoint. A proposed ADR never justifies product code beyond what its approved direction covers.
- Mark every statement as Existing (cite the file), Accepted, Proposed or Unresolved. Name the exact source commit of each branch inspected and say what changed since any earlier pinned commit.
- Fix oversized types by ownership inside the crate (a subsystem owns its state behind a narrow context) before proposing a crate. A new crate needs a dependency-graph or build-time reason. Do not add a service locator, generic event bus, dependency-injection container or asynchronous runtime.
- Changes to `ide-core` and the crates below it belong to the Phase 3 queue owner; the native frontend queue (ADR 0044) consumes shared contracts and does not define them. The core says what exists; the workbench model says where it is.
- When a plan reconciles recommendations with queues, give every recommendation one disposition (immediate, existing package, new package, deferred, rejected or superseded) with its location, and never edit a queued package file without the owner's approval.
