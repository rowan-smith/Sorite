# 0076: Bounded agent sessions for IDE operation

- Status: **Proposed** (2026-12-11), for the owner's review. Not in force.
- Date: 2026-12-11
- Builds on [0026](./0026-ai-tools-and-agent.md), [0051](./0051-contribution-registries.md), [0052](./0052-core-invalidation-events.md), [0053](./0053-caller-identity-and-access-classes.md), [0054](./0054-subsystem-ownership.md), [0056](./0056-ai-platform-and-interoperability.md), [0057](./0057-execution-targets-and-remote-boundaries.md) and [0063](./0063-run-configurations.md); specification: [Agentic operation](../architecture/platform/agentic-operation.md); threat model: [security assessment](../roadmap/agentic-operation-security.md)

## Context

An agent run can read through queries, propose reviewed changes, and run one approved task at a time (ADR 0026). It cannot carry out a multi-step piece of IDE work such as "reproduce this failure under the debugger, find where the state diverges, propose a fix and run the tests that cover it". Doing that with per-call approvals would ask the person to approve dozens of steps; doing it with a standing grant would give an agent power with no boundary. The owner asked for bounded, explicitly authorised agent sessions that reuse the existing capability, command, permission and provider infrastructure, with no UI automation and no AI-specific backend.

## Decision

1. **An agent session is a core subsystem record** (ADR 0054) attached to one agent run. It holds a *charter*, a generation, budgets, a ledger of owned resources and an audit log. It is created only when the person approves a charter, and lazily: with AI disabled or no charter ever approved, it does not exist.
2. **The charter is the grant.** It lists workspace roots (bound to their trust and permission epochs), execution targets (local only), run and test configuration ids (bound to their ADR 0063 fingerprints), opt-in operation classes, budgets and an expiry. The person approves it in fixed first-party native chrome. An agent may request a charter; it never authors one.
3. **The session travels in the host-established call context** (ADR 0053 clarifications), never in request data. The access check gains one rule for agent callers: allow a class only if a live agent session in the call context has it in its charter, the target is in scope, and, for state-changing operations, the target is owned by that session. Commands stay denied to agents, except commands that declare an *agent operation descriptor* (class, target, ownership check) and whose class is in the charter.
4. **Ownership is explicit.** Every resource an agent creates is tagged with its agent session (debug sessions, temporary breakpoints, supervisor process trees, test runs, captures, temporary files). Agents change only what they own. Cleanup removes only what they own, by ownership, never by process id or name.
5. **The person stays in charge.** Interrupt, resume, take over, revoke and end are first-party actions that take effect on the owner thread before the next agent operation is admitted. Automatic revocation on epoch, trust, workspace, configuration fingerprint, provider or model change, AI disabled, and shutdown.
6. **Generations and stale results.** Each agent call carries the session generation it was issued under; mismatches are refused as `Stale`. Late results of cancelled or superseded calls are dropped and recorded (F-2).
7. **Budgets are enforced by the core** on admission: expiry, operation counts, state-changing operation counts, owned resource counts, output bytes and supervisor resource limits where the platform has them. Model-side `AgentLimits` are unchanged.
8. **Complete audit.** Every admitted, refused, stale and cancelled operation is recorded, with values excluded by default; the record is sealed with the cleanup report.
9. **Evidence is typed**: observed, predicted and hypothesis records in the core, with hypotheses citing evidence ids the core resolves.
10. **No new backend.** Operations are capability and command registry entries whose handlers call the same subsystem methods as the person's actions; no subsystem gains an agent-only path or state copy.

## Alternatives considered

- **Per-call approval of every privileged step.** Safe but unusable for multi-step work; trains people to approve without reading.
- **A standing "agent may operate" grant.** Simple; no scope, expiry, ownership or cleanup boundary.
- **UI automation (simulated input, accessibility-tree driving).** Works with any feature without integration; bypasses classification and review, races the person's input, and is untestable as a security boundary. Rejected by the owner's brief.
- **A separate AI backend with its own copy of IDE state.** Easier isolation; the AI would reason about state the person does not see. Rejected.

## Consequences

- One new subsystem, one access rule, an ownership tag on debug sessions, processes and runs, and agent operation descriptors on selected commands.
- Debugger, testing and other subsystems gain session-addressed operations that never move the person's focus.
- The audit trail and charter dialog become security-relevant chrome that the native frontend must keep fixed and first-party.
- External agents (PF-015 seam) use the same sessions once a real adapter is separately approved; nothing here selects a protocol.

## Validation

Queue `/next-impl/agentic/` AG-001 to AG-006: decision-table tests over caller, charter, class, ownership and generation; confused-deputy and forged-context tests; interrupt, takeover, revocation and expiry tests; cleanup tests proving no person-owned breakpoint, session, process or file is touched; AI-disabled tests proving the subsystem is never created and no registry entry, thread or timer exists.
