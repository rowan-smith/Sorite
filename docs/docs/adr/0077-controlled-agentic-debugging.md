# 0077: Controlled agentic debugging (proposed replacement for the AI debugger-control exclusion)

- Status: **Proposed** (2026-12-11), for the owner's review. **Not in force.** Until the owner explicitly approves this record and the security and ownership model of [ADR 0076](./0076-bounded-agent-sessions.md), the existing exclusion stands unchanged: AI cannot control the debugger.
- Date: 2026-12-11
- Would amend: the debugger-control exclusions in [0026](./0026-ai-tools-and-agent.md) ("no … debugger control") and [0056](./0056-ai-platform-and-interoperability.md) (owner requirement of 2026-12-10), and the Phase 3A decision "AI control of the debugger: stays excluded" ([Phase 3A](../roadmap/phase-3a.md)). Builds on [0023](./0023-predictive-debugging.md), [0053](./0053-caller-identity-and-access-classes.md), [0063](./0063-run-configurations.md), [0066](./0066-debug-adapter-transports-and-child-sessions.md) and [0076](./0076-bounded-agent-sessions.md); specification: [Agentic operation, section 6](../architecture/platform/agentic-operation.md#6-agentic-debugging)

## Context

The exclusion was the right default while there was no way to scope, own, interrupt or clean up what an agent did in a debugger: debugger control can run code, change program state and leave breakpoints and processes behind. The debugger is now mature (multi-session, typed breakpoints, child sessions, attach policy, prediction, disassembly), and Sorite's distinctive evidence, deterministic prediction compared with observed execution, is most useful when an agent can gather observations itself. The owner asked to revisit the exclusion through a proposed ADR without removing it before a replacement model is approved.

Today the exclusion is enforced in one place: `caller_rule` in `crates/ide-core/src/access.rs` denies every `Privileged` class except `Process` to `Caller::Agent`.

## Decision (proposed)

1. **Replace the blanket exclusion with fine-grained, opt-in operation classes**, granted only inside an approved agent session charter (ADR 0076): `debug.observe`, `debug.observe.user`, `debug.launch`, `debug.breakpoints`, `debug.execution`, `debug.disassembly`, `debug.terminate`, `prediction.compare`, `tests.run`. For the person nothing changes.
2. **Launch only approved configurations.** An agent starts only run or debug configurations named in its charter whose ADR 0063 fingerprint is unchanged, in a trusted root, through the person's own launch path. It cannot supply a program, arguments, environment, working folder, port or process id. Child sessions inherit the owner and never widen scope (ADR 0066).
3. **Agents control only what they own.** Execution control, agent breakpoints, disassembly and termination apply only to agent-owned debug sessions, addressed explicitly by session, thread and stop generation, never by the person's focus, and never moving the person's focus, caret or editors. Reading a person's session needs `debug.observe.user` plus the existing `ShareDebuggerState` grant for that session.
4. **Agent breakpoints are a separate, temporary layer**: never persisted, sent only to agent-owned sessions, drawn distinctly and removable by the person at any time. A person's breakpoints are never changed, disabled or removed by an agent or by cleanup.
5. **A closed allow-list of DAP requests** is the only thing the agent path can emit. Excluded pending their own ADR and approval: expression evaluation, function evaluation (including implicit getter evaluation during variable expansion), attaching to existing processes, sensitive memory inspection (`readMemory`, registers, raw-address data breakpoints), exception filter changes, data breakpoints, instruction stepping, restart frame and set next statement.
6. **Runtime memory modification stays prohibited and unrepresentable**: no operation class exists for `setVariable`, `setExpression`, `writeMemory`, hot reload or hot swap, or adapter custom requests on behalf of an agent.
7. **Evidence is typed.** Observed values, Sorite's deterministic predictions and the core's comparison of the two are returned as distinct evidence records; model diagnoses are hypotheses citing evidence ids. Fixes are reviewed proposals; verification uses approved test configurations.
8. **Cleanup is owned and bounded**: agent breakpoints removed, agent-owned sessions stopped (debuggee terminated only if the agent launched it), supervisor-owned process trees ended, language-server holds released, audit sealed. Takeover transfers sessions to the person instead.
9. **Order of change.** The access rule is changed only after AG-001 to AG-005 land and pass, at the AG-006 owner checkpoint, in the same commit that marks this record Accepted. Until then the existing deny rule and its test stay.

## Alternatives considered

- **Keep the exclusion.** Safest; the agent can only explain snapshots the person collected, and prediction comparison stays manual.
- **Read-only agent access to the person's sessions only.** Useful and low risk (already partly possible through snapshots); does not let the agent reproduce, narrow down or verify.
- **Let agents drive the person's focused session.** Natural in a chat; races the person, breaks ownership and cleanup, and makes interruption ambiguous. Rejected.
- **Allow evaluation with a "safe" flag.** Adapters cannot guarantee side-effect freedom across languages; rejected for this record and left to a separate ADR.

## Consequences

- The debugger subsystem gains session-addressed operations, an ownership tag and an agent breakpoint layer; the person's behaviour is unchanged.
- The exclusion text in ADRs 0026 and 0056, the AI platform specification, the debugging architecture page, the 036 amendment and the NF-020 and P4-026 packages must be updated in the approving commit; until then they remain authoritative.
- Debugger values reaching a model provider stay governed by the existing sharing grants and redaction; this record grants no new outbound path.
- Hostile debuggee output and variable values become a prompt-injection path and are treated as untrusted, framed data.

## Validation

Queue `/next-impl/agentic/` AG-007 to AG-012: a test that enumerates every DAP request the agent path can emit against the allow-list; ownership, focus and breakpoint-isolation tests with a person's session running alongside; cleanup tests; interruption latency; injection corpus through variable values and program output; prediction comparison tests per ecosystem where prediction exists; AI-disabled overhead measurements.
