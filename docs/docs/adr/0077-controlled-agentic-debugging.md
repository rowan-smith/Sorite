# 0077: Controlled agentic debugging (proposed replacement for the AI debugger-control exclusion)

- Status: **Accepted** by the owner on 2026-12-18 at the AG-006 checkpoint, with the security amendments below and the [Stage B conditions](#formal-acceptance-ag-006-2026-12-18). **In normal sessions on Linux and Windows since 2026-12-22** ([authorisation](#normal-session-authorisation-2026-12-22)); macOS product builds stay without it. Until then it was in force for test builds only: agent debugger access stays out of production builds until AG-011 validation and the owner's explicit acceptance at AG-012; until then the exclusion stands in every product build. Before: direction accepted in principle (2026-12-12), proposed (2026-12-11).
- Date: 2026-12-11
- Would amend: the debugger-control exclusions in [0026](./0026-ai-tools-and-agent.md) ("no … debugger control") and [0056](./0056-ai-platform-and-interoperability.md) (owner requirement of 2026-12-10), and the Phase 3A decision "AI control of the debugger: stays excluded" ([Phase 3A](../roadmap/phase-3a.md)). Builds on [0023](./0023-predictive-debugging.md), [0053](./0053-caller-identity-and-access-classes.md), [0063](./0063-run-configurations.md), [0066](./0066-debug-adapter-transports-and-child-sessions.md) and [0076](./0076-bounded-agent-sessions.md); specification: [Agentic operation, section 6](../architecture/platform/agentic-operation.md#6-agentic-debugging)

## Context

The exclusion was the right default while there was no way to scope, own, interrupt or clean up what an agent did in a debugger: debugger control can run code, change program state and leave breakpoints and processes behind. The debugger is now mature (multi-session, typed breakpoints, child sessions, attach policy, prediction, disassembly), and Sorite's distinctive evidence, deterministic prediction compared with observed execution, is most useful when an agent can gather observations itself. The owner asked to revisit the exclusion through a proposed ADR without removing it before a replacement model is approved.

Today the exclusion is enforced in one place: `caller_rule` in `crates/ide-core/src/access.rs` denies every `Privileged` class except `Process` to `Caller::Agent`.

## Decision (proposed)

1. **Replace the blanket exclusion with fine-grained, opt-in operation classes**, granted only inside an approved agent session charter (ADR 0076): `debug.observe`, `debug.observe.user`, `debug.launch`, `debug.breakpoints`, `debug.execution`, `debug.disassembly`, `debug.terminate`, `prediction.compare`, `tests.run`. AG-014 adds `profile.capture` and `artifacts.inspect` within the D12 Stage C scope (profiling of own launches only, read-only listings and artifacts). AG-017 adds `http.send` within D12's "HTTP to loopback of agent-launched configurations": saved requests only, each approved by the person and bound to what it sends. For the person nothing changes.
2. **Launch only approved configurations.** An agent starts only run or debug configurations named in its charter whose ADR 0063 fingerprint is unchanged, in a trusted root, through the person's own launch path. It cannot supply a program, arguments, environment, working folder, port or process id. Child sessions inherit the owner and never widen scope (ADR 0066).
3. **Agents control only what they own.** Execution control, agent breakpoints, disassembly and termination apply only to agent-owned debug sessions, addressed explicitly by session, thread and stop generation, never by the person's focus, and never moving the person's focus, caret or editors. Reading a person's session needs `debug.observe.user` plus the existing `ShareDebuggerState` grant for that session.
4. **Agent breakpoints are a separate, temporary layer**: never persisted, sent only to agent-owned sessions, drawn distinctly and removable by the person at any time. A person's breakpoints are never changed, disabled or removed by an agent or by cleanup. Initially agents may set **unconditional** source and function breakpoints with **validated numeric hit counts** only; conditions, expression-bearing hit conditions and interpolated logpoints evaluate expressions and are excluded with expression evaluation (owner amendment 1).
5. **A closed allow-list of DAP requests** is the only thing the agent path can emit. Excluded pending their own ADR and approval: expression evaluation, function evaluation (including implicit getter evaluation during variable expansion), attaching to existing processes, sensitive memory inspection (`readMemory`, registers, raw-address data breakpoints), exception filter changes, data breakpoints, instruction stepping, restart frame and set next statement.
6. **Runtime memory modification stays prohibited and unrepresentable**: no operation class exists for `setVariable`, `setExpression`, `writeMemory`, hot reload or hot swap, or adapter custom requests on behalf of an agent.
7. **Evidence is typed.** Observed values, Sorite's deterministic predictions and the core's comparison of the two are returned as distinct evidence records; model diagnoses are hypotheses citing evidence ids. Fixes are reviewed proposals; verification uses approved test configurations.
8. **Cleanup is owned and bounded**: agent breakpoints removed, agent-owned sessions stopped (debuggee terminated only if the agent launched it), supervisor-owned process trees ended, language-server holds released, audit sealed. Takeover transfers sessions to the person instead.
9. **Order of change.** The access rule is changed only after AG-001 to AG-005 land and pass, at the AG-006 owner checkpoint, in the same commit that marks this record Accepted. Until then the existing deny rule and its test stay. AG-006 is the architectural and access-policy decision only: until AG-011's end-to-end security validation and the owner's acceptance at AG-012, agent debugger access is reachable only from controlled implementation and test paths, never in a normal person's session.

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

## Owner decisions and security amendments (2026-12-12)

The owner accepted the direction of this record in principle (D3) with the following. They bind AG-002 to AG-012.

1. **Breakpoint expression evaluation.** Conditional breakpoints, expression-bearing hit conditions and interpolated logpoints can make the adapter evaluate expressions or call functions. Agents may initially set only unconditional source and function breakpoints and validated numeric hit counts. Any breakpoint feature that evaluates expressions needs the same separate approval as expression evaluation. The person's own conditional breakpoints and logpoints are considered explicitly when an agent-owned session is built: by default they are **not sent** to agent-owned sessions (the agent is told which were withheld), because sending them would make the adapter evaluate on the agent's behalf; a person may include them for one charter in the charter dialog.
2. **Policy versus feature enablement.** AG-006 decides architecture and access policy. Agentic debugging is not available in normal sessions until AG-011's end-to-end security validation and the owner's acceptance at AG-012; before that, any agent debugger access is limited to controlled implementation and test paths (test builds and fixtures, behind a compile-time or test-only switch that release builds cannot enable).
3. **Authorisation.** Caller, charter restrictions, ownership and generation survive every nested call; existing agent tools, `run_task` included, are no path around the charter; fingerprints cover effective execution inputs and are revalidated immediately before launch (ADR 0076, owner decisions).
4. **Adapter inspection.** DAP capability declarations are not proof that inspection is side-effect free. Sorite keeps an **explicitly verified adapter inspection policy**: per adapter and version range, which inspection requests are verified not to evaluate getters or functions, with the test that verified it. Unknown adapters, unknown versions and unverified operations are refused. Unrelated capabilities are never read as guarantees.
5. **Interruption and takeover.** Request cancellation is distinct from effect cancellation; requests already sent to an adapter are tracked until their outcome is known; takeover completes only after the debugger's actual state (threads, stop state, breakpoints the adapter verified) is reconciled, and no late cleanup or stale operation may then change the transferred session.
6. **Global limits (D4, D9).** One live agent-owned debug session **globally**, counting child sessions and every concurrent agent. Other budgets aggregate across agents and use monotonic elapsed time.
7. **Removed breakpoints (D5).** An agent cannot recreate a breakpoint the person removed in that session, at the same or an **equivalent location** (the same resolved source position after path normalisation and the adapter's line adjustment, or the same function by qualified name).
8. **User sessions (D7).** Observing a person's session needs explicit session-scoped permission naming that session; such sessions are never controlled by an agent.
9. **Takeover (D8).** Approved, keeping clearly labelled temporary breakpoints.

## Formal acceptance (AG-006, 2026-12-18)

The owner accepted this ADR as proposed on 2026-12-18 at the AG-006 checkpoint, including every security amendment approved earlier, and approved Stage B of agentic debugging (AG-007 onward) with these conditions:

- Agent debugger access stays restricted to controlled test builds until AG-011 validation and an explicit acceptance at AG-012.
- Production builds cannot enable the test-only access path through configuration or environment variables.
- Every operation keeps the charter's restrictions, ownership, caller identity and generation checks.
- Debug adapter inspection capabilities that are unknown or unverified fail closed.
- Interrupting, taking over and cleaning up an agent session never affect resources the person owns.
- The outstanding process containment limits stay documented, and are resolved or explicitly assessed before production enablement.
- The guarantees with AI turned off (no resources used, no functionality reachable) stay intact.

Evidence: [AG-006](../roadmap/agentic-operation-validation.md#ag-006).

## Proposed amendment: containment before normal sessions (2026-12-19)

At AG-012 the owner chose to accept agentic debugging only after the process containment gaps are closed. [ADR 0102](./0102-agent-process-containment.md) proposes how; until it is accepted, implemented, tested adversarially and accepted again at AG-012, agent debugger access stays test-build only and Stage C does not start. On macOS, agentic debugging in normal sessions stays unavailable until its adapter policy and containment are accepted separately (owner, 2026-12-19).

## Normal-session authorisation (2026-12-22) {#normal-session-authorisation-2026-12-22}

The owner authorised agentic debugging in normal sessions on verified Linux and Windows configurations, and Stage C under its existing plan. The authorisation followed the AG-011 validation, the AG-012 containment acceptance ([ADR 0102](./0102-agent-process-containment.md)) and the E-07 acceptance. AG-012 is closed.

**What changed in the code.** The compile-time test-build switch was replaced by a platform switch. `AGENT_DEBUG_PLATFORM` is true on Linux and Windows. `AGENT_DEBUG_AVAILABLE` is that platform switch, or a test build. No setting, file or environment variable changes either.

**What still decides each operation, unchanged:**

| Layer | Rule |
|---|---|
| Platform | Linux and Windows. macOS product builds refuse every agent session ("not available on this platform") |
| Adapter, version, OS | Only rows of the verified table: lldb-dap 18.x on Linux, lldb-dap 22.x on Windows. Any other adapter, version, OS or unknown version is refused before anything starts |
| Protocol request | Only `threads`, `stackTrace`, `scopes` and `variables` for lldb-dap. Other reads, such as disassembly and loaded sources, are refused, not emulated |
| Operation class | Only the classes of landed packages (AG-007 to AG-009, `tests.run` since AG-013, `profile.capture` and `artifacts.inspect` since AG-014, `http.send` since AG-017); later classes wait for their packages |
| Never | Expression or function evaluation, conditional breakpoints from the agent, attach, sensitive memory reads, runtime modification, `runInTerminal`, unrestricted shell or `run_task` |
| Session | Explicit charter approval, ownership, generation checks, takeover, cancellation, revocation, audit and cleanup, as accepted |
| Resources | The D9 budgets and machine-aware aggregate limits, reported as kernel-enforced, monitored or unavailable. Containment is not a security sandbox |
| AI off | No agent session, no agent tools, no supervisor, no thread, no timer |

**Verification in a product build.** `crates/ide-agent-product` links ide-core without its `testing` feature, as the released application does. On every platform it checks the build facts, the class table, the adapter table, an unsupported adapter, unauthorised operations and AI off. On Linux and Windows CI it also runs a real agent session with the verified lldb-dap. The agent launches a CMake program, stops at its own breakpoint and reads a local through the product's own containment. Unverified reads are refused, and the agent ends its session. Evidence: [ledger](../roadmap/agentic-operation-validation.md#ag-012-normal-sessions).

**Not changed.** The WebView frontend has no agent session views and sets no supervisor program, so agent launches there fail closed. Stage C packages (AG-013 to AG-019) keep their scheduled positions and security requirements. Docker orchestration waits for DS-016; database tooling and remote targets keep their own approval gates.
