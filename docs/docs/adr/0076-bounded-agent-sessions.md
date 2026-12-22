# 0076: Bounded agent sessions for IDE operation

- Status: **Accepted** by the owner on 2026-12-18 at the AG-006 checkpoint, with the decisions and security amendments below. Before: accepted in principle (2026-12-12), proposed (2026-12-11).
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

## Owner decisions (2026-12-12)

The owner approved placement option A and decisions D1 to D12 with these clarifications and amendments. They are part of this decision.

- **Placement (D1).** Stages A and B run at the start of Phase 4, after Phase 3 039 and before P4-026, P4-027, P4-033 and P4-034. Phase 3 036 is unchanged. AG-002's session-addressed debugger refactor may land earlier only with the Phase 3 queue owner's agreement, and without agent access or a security policy change.
- **Acceptance (D2).** Accepted in principle; formal acceptance at AG-006.
- **No standing charters (D10).** One charter per agent run; no reuse across runs.
- **External agents (D11).** Gated on a separately approved adapter and F-2 compliance.
- **Authorisation (amendment 3).** Every agent operation keeps caller identity, charter restrictions, resource ownership and generation through every nested subsystem call. Existing agent tools, `run_task` included, must not offer a path around charter restrictions: inside an agent session they are admitted only through the charter; outside one they keep today's per-run approval. Configuration fingerprints are checked against the **effective** execution inputs (compound components, inherited settings, resolved toolchains and targets, resolved environment names) and revalidated immediately before execution.
- **Interruption and takeover (amendment 5).** Cancelling a request is not cancelling its effects. Operations already dispatched to an adapter, process or service are tracked as in flight until their outcome is known or reconciled. Takeover completes only after the subsystem's actual state is reconciled; from the moment takeover starts, no late cleanup or stale agent operation may change a resource being transferred to the person.
- **Global budgets and audit (D6, D9, amendment 6).** Budgets apply per session **and in aggregate across all agent sessions**: sessions, child sessions, processes, pending operations and audit storage. Elapsed time uses a monotonic clock. Refused operations are bounded as well as admitted ones (a refusal flood ends the session). Audit records go to private per-user storage, with per-session and aggregate size limits, retention of 30 days and 256 sessions, no runtime values or secrets by default, and a clear distinction between recorded metadata and runtime evidence. If the audit cannot record, agent operations stop (fail closed) and the person is told.
- **Broader orchestration (D12, amendment 7).** Each Stage C package keeps its subsystem's existing permission and execution policies; agent ownership is an additional requirement, never a substitute. Optional or gated packages never block approved work; they are deferred explicitly.
- **Engineering.** The agent is a first-class consumer of Sorite's existing intelligence and subsystems, not a separate backend; shared capability architecture, lazy activation, bounded asynchronous execution, reviewed changes and the AI-disabled resource guarantee are mandatory.

## Formal acceptance (AG-006, 2026-12-18)

The owner accepted this ADR as proposed on 2026-12-18 at the AG-006 checkpoint, including every security amendment approved earlier, and approved Stage B of agentic debugging (AG-007 onward) with these conditions:

- Agent debugger access stays restricted to controlled test builds until AG-011 validation and an explicit acceptance at AG-012. (Authorised in normal sessions on Linux and Windows on 2026-12-22: [ADR 0077](./0077-controlled-agentic-debugging.md#normal-session-authorisation-2026-12-22).)
- Production builds cannot enable the test-only access path through configuration or environment variables.
- Every operation keeps the charter's restrictions, ownership, caller identity and generation checks.
- Debug adapter inspection capabilities that are unknown or unverified fail closed.
- Interrupting, taking over and cleaning up an agent session never affect resources the person owns.
- The outstanding process containment limits stay documented, and are resolved or explicitly assessed before production enablement.
- The guarantees with AI turned off (no resources used, no functionality reachable) stay intact.

Evidence: [AG-006](../roadmap/agentic-operation-validation.md#ag-006).
