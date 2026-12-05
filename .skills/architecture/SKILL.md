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
