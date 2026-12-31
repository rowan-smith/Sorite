---
title: Agentic IDE operation and controlled agentic debugging
sidebar_label: Agentic operation
---

# Agentic IDE operation and controlled agentic debugging

:::info[Status: implemented; normal sessions on Linux and Windows]

The owner approved the plan on 2026-12-12: placement option A, decisions D1 to D12 and security amendments 1 to 7 ([plan, owner decision](../../roadmap/agentic-operation.md#owner-decision-2026-12-12)). ADRs [0076](../../adr/0076-bounded-agent-sessions.md) and [0077](../../adr/0077-controlled-agentic-debugging.md) were accepted at AG-006 (2026-12-18).

Stages A and B (AG-001 to AG-012) are built. Agentic debugging has been available in normal sessions on Linux and Windows since 2026-12-22 ([authorisation](../../adr/0077-controlled-agentic-debugging.md#normal-session-authorisation-2026-12-22)). macOS product builds stay without it. Containment is [ADR 0102](../../adr/0102-agent-process-containment.md).

Stage C is built except for Docker Services (AG-016) and databases (AG-018), which wait for work outside this queue ([final checkpoint](../../roadmap/agentic-operation-validation.md#ag-019)). Evidence: [validation ledger](../../roadmap/agentic-operation-validation.md). Threat model: [security assessment](../../roadmap/agentic-operation-security.md). Queue: `/next-impl/agentic/`.

:::

## 1. Purpose

Sorite's AI can read, explain and propose today. It cannot *operate* the IDE: it cannot start a debug session, set a breakpoint, step, or run the verification tests that would confirm a fix, except for one approved task at a time. This specification extends the [AI platform](./ai-platform.md) so that an agent can carry out a bounded piece of IDE work, debugging first, under an explicit charter the person approved, with every operation going through the same core subsystems, registries and access check a person's own actions use.

It is a design for **operation, not automation of the interface**. There is no UI automation, no simulated input, no general command dispatch and no AI-specific backend. An agent sees exactly the authoritative subsystem state a person sees, and changes it only through typed, classified, audited operations.

## 2. Principles

1. **One backend.** Agent operations are registry entries (capabilities and commands, [ADR 0051](../../adr/0051-contribution-registries.md)) whose handlers call the same subsystem methods the native frontend calls. No subsystem has an agent-only path, and no agent-only copy of state exists.
2. **One access check, all the way down.** Caller identity, charter restrictions, resource ownership and generation travel with every nested subsystem call (amendment 3). Existing agent tools, `run_task` included, are not a path around a charter: inside an agent session they are admitted only through it. Every agent operation passes the core's access check ([ADR 0053](../../adr/0053-caller-identity-and-access-classes.md)) with a caller established by the AI host and a call context naming the agent session. Nothing in a request, a model output or a protocol message can name or widen the session.
3. **Charter, not standing power.** An agent operates only inside an *agent session* whose charter (scope, operation classes, budgets, expiry) the person approved in fixed native chrome. Without a live session, an agent keeps exactly today's rights.
4. **Ownership is explicit.** Every resource an agent creates (a debug session, a temporary breakpoint, a test run, a profile capture, a temporary file) is tagged with the owning agent session. An agent can change only what it owns. Cleanup removes only what it owns.
5. **The person stays in charge.** The person can interrupt, take over, revoke or end an agent session at any time, and that takes effect on the owner thread before any further agent operation is admitted.
6. **Evidence is typed.** Observed runtime facts, deterministic predictions and AI hypotheses are different types with different provenance, and the interface never presents one as another.
7. **Changes stay reviewed.** Code changes are proposals reviewed by the person through the transaction engine (Existing). An agent session never applies one.
8. **Zero cost when off.** With AI disabled, or with no agent session ever started, nothing in this design runs, allocates per-frame state, holds a thread or a timer, or adds work to the typing path.

## 3. What exists today (reconciliation)

Verified on `claude/project-thread-yyz7ay` at 9bf766b (2026-12-11) and re-checked at AG-001 on `d0379f4c` (2026-12-18); the full table and inventories are in the [validation ledger](../../roadmap/agentic-operation-validation.md#ag-001-section-3).

| Area | Existing | Relevance |
|---|---|---|
| Caller identity | `Caller::Agent { run, provider, model }` built by the AI host (`ide-contracts/src/runtime.rs`); call context with delegate chain (ADR 0053 clarifications) | The agent session is added to the host-established call context, not to `Caller` fields a request could carry. |
| Access classes | `AccessClass::{Event, Query(Sensitivity), Command, Proposal, Privileged(Privilege)}`; `Privilege::DebuggerControl` exists | The vocabulary already names debugger control; ADR 0077 subdivides it. |
| Agent rule | `caller_rule`: agents get events, queries and proposals under sharing; `Privileged(Process)` with confirmation; **every other privileged class and every command is denied** | The single enforcement point to change, only after approval. |
| Where debugger control is enforced (AG-001) | No subsystem asks for `Privilege::DebuggerControl`, and the debugger's methods on `Ide` do not call the access check. Agents are kept out because no capability, tool or command exposes a debugger method to them | AG-004 routes every agent debugger operation through the access check; `caller_rule` alone is not the boundary. |
| Agent runs | `ide_ai::run` run table owned by the core session; `AgentLimits` (iterations, tool calls, tokens, bytes, wall, files, cost); grant bound to root, epoch, provider, model | An agent session is attached to one run and adds IDE-side budgets to the model-side limits. |
| Debugger | Multi-session (four live), parent and child sessions, focus, breakpoint store, function, data and exception breakpoints, memory and disassembly reads, instruction stepping, attach policy (`ide_core::attach`), `debug_snapshot` (read-only, observed vs predicted) | The operations exist. They act on the **focused** session, so an agent path needs session-addressed variants that never move focus. |
| Breakpoints | `BreakpointStore` persists the person's breakpoints to `breakpoints.toml`; data breakpoints are per session | No owner field. Agent breakpoints must be a separate, never-persisted layer. |
| Run configurations | ADR 0063: typed configurations, fingerprints, compound runs, secrets kept out of previews | "Approved run/debug configuration" is a configuration id plus its fingerprint. |
| Processes | `ide-process` supervisor; `Owner` is a struct `{ workspace, provider, operation }` attributing a process to a provider operation, process trees, termination | Agent-owned processes need a new agent-session attribution beside `Owner`; termination by ownership, never by process id. |
| Prediction | `ide_core::prediction`, six ecosystems (Phase 3 020); snapshot separates observed values and predictions | Comparison of prediction and observation becomes a core-computed record. |
| Artifacts | Read-only listings and disassembly (Phase 3 021 to 025) | Read-only inspection maps directly. |
| Tasks and tests | `run_task` with an approved `ExecutionPlan` bound to fingerprint and epoch (ADR 0026); test discovery, runs, debugging and coverage (Phase 3 026 and 027, `test_explorer.rs`, `coverage.rs`) | Verification runs reuse these plans. |
| Interop seam | `ExternalAgent`, `ExternalToolSource` (PF-015), F-2 rules for real adapters | External agents get the same sessions, only after a real adapter is separately approved. |

## 4. The agent session model

### 4.1 Shape

An **agent session** is a core subsystem record (ADR 0054), created only when a person approves a charter, and attached to exactly one agent run (`ide_ai::run`). It is not a thread, a process or a background service; it is state the owner thread consults when an agent call arrives.

Implemented in `ide_core::agent_sessions` (AG-003): the `AgentSessions` subsystem is an `Option` on `Ide` that stays `None` until the first approved charter, and AI being off refuses approval. The wire types (`AgentSessionId`, `OperationClass`, `CharterBudgets`, `CharterRequest`) are in `ide_contracts::wire`; the approved `Charter` exists only in the core.

```mermaid
flowchart LR
  run[Agent run: model limits] --- as[Agent session: charter, budgets, generation, owned resources, audit]
  as --> acc[Access check]
  acc --> dbg[Debugger subsystem]
  acc --> bp[Agent breakpoint layer]
  acc --> rc[Run configurations and tasks]
  acc --> tests[Testing]
  acc --> pred[Prediction]
  acc --> art[Artifacts]
  dbg & rc & tests --> sup[Process supervisor: owner = agent session]
```

### 4.2 Charter

The charter is the exact grant the person approves. It is shown in fixed first-party native chrome (never a WebView, never model-authored text without framing), fingerprinted, and bound once.

| Field | Meaning | Bound to |
|---|---|---|
| Workspace scope | One or more workspace roots (`RootId`) | Each root's trust and permission epoch at approval |
| Targets | Execution targets (ADR 0057): local only until remote is separately approved | Target identity |
| Run configurations | Configuration ids the agent may start, each with its effective fingerprint at approval | The effective fingerprint (AG-004): the configuration with this platform's overrides, scope, folder, the folder's execution target, the toolchain its requirement resolves to now, and the same for each compound component and `before` configuration. Any change invalidates that entry; it is checked again immediately before execution (`Ide::agent_configuration_current`) |
| Test scope | Test configurations, or a discovered test selector within them (never free arguments) | Test configuration fingerprint |
| Operation classes | The classes in section 5 the agent may use, each opt-in | Class identifiers and contract version |
| Budgets | Section 4.4 | Enforced by the core |
| Expiry | Default 30 minutes, at most 4 hours, measured on the monotonic clock from approval (a wall-clock jump neither shortens nor extends it) | Monotonic clock |
| Sharing | Which sensitivities may leave the computer to the model provider (existing sharing grants) | Provider, model, endpoint (existing grant binding) |
| Purpose | The person's stated goal, shown in the audit | Audit only; grants nothing |

Targets are not a charter field yet: every charter is bound to the local target, and the field arrives with remote targets (P4-039, separately gated).

The charter is **not** model-authored. An agent may *request* a charter (a typed request listing classes, configurations and budgets it wants); Sorite renders the request in its own words, the person edits or declines it, and only the approved version exists. A request that names a configuration, root or class the agent could not have learned through authorised queries is shown as such. In the core, a `CharterRequest` (size-limited, unknown fields refused) becomes a `CharterDraft` the dialog shows: roots resolve to open folders at their current epoch, configurations to their fingerprints, budgets are clamped, and anything that does not exist is listed as unknown. Approval checks the epochs and fingerprints again. `Charter` has private fields, no public constructor and no `Deserialize`, so no request data can become one.

### 4.3 Lifecycle

```mermaid
stateDiagram-v2
  [*] --> Requested: agent run asks for a charter
  Requested --> Active: person approves (fingerprint, epochs)
  Requested --> [*]: declined
  Active --> Paused: person interrupts
  Paused --> Active: person resumes
  Active --> Draining: completed, budget exhausted, expired, revoked, epoch or fingerprint change, run cancelled
  Paused --> Draining: person ends or revokes
  Active --> TakenOver: person takes over
  Paused --> TakenOver: person takes over
  TakenOver --> Draining
  Draining --> Closed: cleanup done (section 7), audit sealed
  Closed --> [*]
```

- **Generation.** The session holds a generation counter, incremented on every transition and on every revocation of part of the charter. Each agent call carries the generation it was issued under; the access check rejects a mismatch as `Stale`.
- **Paused** admits no operation that changes state (launch, step, continue, breakpoints, runs). Queries continue only if the person chose "pause actions, keep reading".
- **TakenOver** transfers the debug sessions, runs and captures the agent owns to the person (section 7.3). The agent loses every right on them at once.
- **Draining** admits nothing from the agent; only cleanup runs.

### 4.4 Budgets

Model-side limits stay in `AgentLimits`. The agent session adds IDE-side budgets, all enforced by the core on admission, never trusted from the agent:

| Budget | Default (proposed) | Notes |
|---|---|---|
| Wall-clock expiry | 30 minutes | Hard end; Draining at expiry |
| Operations | 500 | Every admitted call counts, queries included |
| State-changing operations | 200 | Launch, step, continue, pause, breakpoint, run |
| Live agent debug sessions | 1 **globally** | Counting child sessions and every concurrent agent; the person always keeps at least three of the four (owner decision D4) |
| Agent breakpoints | 16 | Source and function breakpoints together |
| Launches and test runs | 10 | Each needs an approved configuration |
| Steps between stops | No limit per step, 100 stops per session | Prevents step loops |
| Inspection output | 4 MiB to the model in total, 64 KiB per call | Bounded, truncated with a marker |
| Process resources | Supervisor limits where the platform has them (CPU time, memory) | Job objects on Windows depend on ADR 0064 E-02; recorded as a limitation where unavailable |
| Concurrency | One state-changing agent operation in flight per agent session | Same rule as the existing agent loop (ADR 0026) |

**Aggregate limits (owner decision D9, amendment 6).** Every budget above also applies across all agent sessions together: live sessions and child sessions, supervisor processes, pending operations, output bytes and audit storage. Elapsed time is measured with a monotonic clock, never wall-clock time that can jump. Refused operations count too: more than 50 refusals in a session, or 10 in a minute, ends it, so a model cannot flood the access check. The defaults are provisional and are reviewed at AG-012.

**Several runs (AW-006).** The AI host now holds a bounded set of agent runs (2 live per workspace and 4 in total by default, at most 4 and 8; one run that may change files per folder), each with at most one agent session, so the aggregate limits above are what keeps concurrent runs in check. See [ADR 0081 implementation notes](../../adr/0081-conversations-agent-runs-and-execution-authority.md#implementation-notes-aw-006).

Exhausting a budget is a typed result the model sees and moves the session to Draining for wall clock and operations; for counted resources it refuses the next acquisition only.

### 4.5 Interruption, takeover, cancellation and revocation

All four act on the owner thread, synchronously, before the next agent operation is admitted:

1. Set the session state and bump the generation. From this point every queued or in-flight agent call is stale.
2. Cancel the run's `CancelToken` where the action ends the session (existing).
3. Late responses (DAP replies, test results, tool output) for calls issued under an older generation are dropped and recorded, never published to the agent (F-2 late-result rejection).
4. Then cleanup or transfer proceeds asynchronously and boundedly (section 7).

**Request versus effect (amendment 5).** Refusing or cancelling a request does not undo what it already caused. Every operation already dispatched to an adapter, a process or a service stays in the session's *in-flight* list until its outcome is known (a response, a `stopped` or `continued` event, process exit) or is reconciled by reading the subsystem's actual state. The person sees in-flight effects ("a step was already sent; the program may still move one line"). Cleanup and takeover wait for, or reconcile, in-flight operations before declaring a resource stopped or transferred.

Revocation is also automatic on: permission epoch change of any root in scope, trust withdrawal, workspace switch, a change to an approved configuration's fingerprint (that configuration only), provider, model or endpoint change (existing grant binding), AI being disabled, and Sorite shutting down.

The interrupt control is fixed first-party chrome, always visible while a session is active (status bar item and the debugger toolbar), reachable by keyboard, and never obscurable by agent output. Interrupt latency target: the next agent operation is refused within one owner-thread turn; the debuggee itself is paused only if the person chooses "interrupt and pause".

### 4.6 Audit trail

Every agent session keeps an append-only, bounded audit log, owned by the core:

- One record per admitted, refused, stale or cancelled operation: time, session generation, caller chain, operation id and class, target resource ids, outcome, budget counters after the call.
- Values are **not** recorded by default (variable values, memory, test output). The record holds sizes and a hash so the person can match what the model saw against the sealed sharing preview. Recording values is a per-session opt-in (owner decision D6).
- Session start (the approved charter and its fingerprint), every transition and the cleanup report are records.
- Kept in memory while the session lives (bounded); persisted on close to **private per-user storage** (owner-only permissions, the same protection as other private Sorite state), never into the workspace or version control. Retention 30 days and 256 sessions, with a per-session limit (proposed 1 MiB) and an aggregate limit (proposed 64 MiB); the oldest sessions are pruned first.
- Records hold metadata (what was asked, of what, with what outcome). They are not runtime evidence: an audit record that a variable was read is not the value, and the view labels the two differently. No runtime values or secrets are recorded by default; the opt-in for values is per session and its records are marked as containing runtime data.
- **Fail closed.** If an audit record cannot be written (memory bound, storage full, write error), no further agent operation is admitted, the session moves to Paused, and the person sees why. Overload never drops records silently.
- Viewable in the agent session view; exportable as JSON by the person.

The audit trail is the same mechanism as `ide_core::access::AuditEntry`, extended with the agent session id; it is not a second logging system.

## 5. Operation classes

`Privilege::DebuggerControl` is today a single class that agents never get. ADR 0077 replaces it, for agent callers, with fine-grained operation classes. For the person (`Caller::User`) nothing changes.

| Class | Operations | Default for agents | Gate |
|---|---|---|---|
| `debug.observe` | Session list, threads, stack frames, scopes, variables (bounded, paged), loaded sources, stop reasons, output events of **agent-owned** sessions | Off | Charter; `Query(Debugger)` sharing for what leaves the computer |
| `debug.observe.user` | The same reads on a session the person started; never control | Off | Charter plus explicit permission scoped to that one session (D7) |
| `debug.launch` | Start an approved run or debug configuration in debug mode | Off | Charter lists the configuration id and fingerprint; root trusted |
| `debug.breakpoints` | Add and remove **agent-owned** unconditional source and function breakpoints, with an optional validated numeric hit count | Off | Charter |
| `debug.execution` | Continue, pause, step over, step into, step out on an agent-owned session, addressed by session and thread | Off | Charter |
| `debug.disassembly` | Read-only disassembly and instruction-level stack positions of an agent-owned session | Off | Charter and adapter capability |
| `debug.terminate` | Stop an agent-owned session; terminate the debuggee only if the agent launched it | Implied by `debug.launch` | Ownership |
| `prediction.compare` | Retrieve Sorite's deterministic prediction and the core's comparison with observed values | Off | Charter; prediction exists for the language |
| `tests.run` | Run approved test configurations or discovered tests within them | Off | Charter |
| `profile.capture` | Launch an approved **profile** configuration under its profiler for at most 60 s and 32 MiB; read and stop own captures (AG-014) | Off | Charter |
| `artifacts.inspect` | Inspect an approved configuration's program read-only; make compiler listings of its project's sources through the installed listing provider (AG-014) | Off | Charter |
| `http.send` | Send a saved request of a saved `.http` file to a loopback destination while the agent's own launch runs; each request needs the person's approval, bound to destination, method, content, credentials and environment (AG-017) | Off | Charter plus per-request approval |

| `build.run` | Build the program an approved configuration launches, in a form in which the build tool downloads nothing; each build plan needs the person's approval (AG-020, [below](#agent-builds)). Cargo, on Linux and Windows | Off | Charter plus an approval of the build plan |

Separately considered, **not part of this proposal**, each needing its own ADR and the owner's approval before any agent may use it:

| Capability | Why it is separate |
|---|---|
| Expression evaluation (`evaluate` in watch, hover or REPL context) | Adapters run arbitrary code in the debuggee; side effects are unbounded and unverifiable. |
| Function evaluation (property getters, `toString`, implicit calls during variable expansion) | Same as above, and implicit: adapters may evaluate while expanding a variable. Agent variable reads request adapters' "no side effects" options where offered (for example `evaluateName` is never evaluated, `supportsSuspendDebuggee` honoured) and refuse to expand where the adapter cannot promise it. |
| Attaching to existing processes | The process was not started under the charter; ADR 0066 makes attach a person-only action. |
| Sensitive memory inspection (`readMemory`, data breakpoints on raw addresses, registers) | May expose secrets, keys and other processes' data mapped in; redaction is not possible on raw bytes. |
| Breakpoint conditions, expression-bearing hit conditions, interpolated logpoints | Make the adapter evaluate expressions or call functions (owner amendment 1) |
| Exception filter changes, data breakpoints, instruction stepping, restart frame, set next statement (`goto`) | Change what the program does or where it resumes. Proposed as later, individually approved extensions. |

**Prohibited, not representable:** runtime memory modification. `setVariable`, `setExpression`, `writeMemory`, hot reload and hot swap, and any adapter custom request are never sent on behalf of an agent caller. There is no operation class for them; the debugger's agent path is a closed allow-list of DAP requests, checked by a test that enumerates every request the agent path can emit.

## 6. Agentic debugging

### 6.1 Session-addressed operations

Every agent debugger operation names its target explicitly: `(agent session id, generation, debug session id, thread id, stop generation)` for execution control, plus `frame id` for inspection. The core resolves them against the debugger subsystem's authoritative state; it never uses the person's focus. Agent operations never move focus, never open or scroll editors, never move the caret and never select a frame or thread in the person's view (the existing tool purpose that "never moves the caret" generalises to the debugger).

This needs a small, behaviour-preserving refactor of `ide_core::debug`: each focused-session method gains a session-addressed form, and the person's commands call it with the focused session. Package AG-002 does that, before any agent exposure.

### 6.2 Launching approved configurations

- The agent names a run configuration id from the charter. The core checks that the fingerprint of the **effective** execution inputs (compound components, inherited settings, resolved toolchain and execution target, environment variable names, working folder, program) equals the approved one, immediately before execution and again for each compound component as it starts, the root is trusted at the approved epoch, and the launch and debug session budgets allow it.
- The launch goes through the same `start_run_configuration` path the person uses (ADR 0063), in debug mode, with the session tagged `owner = AgentSession(id)`. Environment, working folder and secrets are resolved by the core; the agent never sees secret values and cannot supply arguments, environment or a program path.
- Compound configurations are allowed only if every component is itself in the charter.
- Child sessions (ADR 0066) inherit the agent owner and the parent's scope; they never widen it, and they count against the agent's session budget.
- `runInTerminal` stays refused (ADR 0066).

### 6.3 Agent-owned temporary breakpoints

Agent breakpoints are a **separate layer** in the debugger subsystem, never in `BreakpointStore` and never written to `breakpoints.toml`.

- Each agent breakpoint has an id, the owning agent session, a location (source line or function) and an optional hit count, validated as a plain positive integer before it is sent (adapters treat hit conditions as expressions, so anything else is refused). No conditions and no log messages until expression evaluation is separately approved.
- DAP's `setBreakpoints` replaces a source's whole set. The debugger computes each source's set as *person's breakpoints ∪ agent breakpoints for sessions that agent owns*, so:
  - Agent breakpoints are sent **only to agent-owned debug sessions**. A person's session never receives them.
  - Person's **unconditional** breakpoints are sent to agent-owned sessions too (they are the person's intent for any run of their code). The person's conditional breakpoints, expression hit conditions and logpoints are **withheld** by default, because the adapter would evaluate them during the agent's run; the agent is told which were withheld, and the person may include them for one charter in the charter dialog (amendment 1). A stop on a person's breakpoint inside an agent-owned session is reported to the agent as `stopped(reason: user_breakpoint)`; the agent may continue from it, but cannot change or remove it.
  - On a line where the person has a breakpoint, an agent breakpoint is refused with a typed reason (one breakpoint per line is what adapters honour); the agent still sees stops there.
- Agent breakpoints are drawn distinctly in the gutter (a role and an icon from the shared tokens, with an accessible name naming the agent session), and listed in the Breakpoints view under their own group, so the person can always see and remove them.
- The person can remove or disable an agent breakpoint at any time; the agent sees `removed_by_user` and cannot re-add it in that session, at the same location or an equivalent one: the same resolved position after path normalisation and the adapter's line adjustment, or the same function by qualified name (owner decision D5).

Implemented in AG-007; in normal sessions on Linux and Windows since 2026-12-22 (test builds before); evidence and limits: [AG-007 ledger](../../roadmap/agentic-operation-validation.md#ag-007).

### 6.4 Execution control

Continue, pause, step over, step into and step out on an agent-owned session, addressed by thread. Each is admitted only if:

- the session is agent-owned and not taken over;
- the thread is in the expected state (stopped for steps and continue; running for pause) at the given stop generation;
- the stop budget allows it.

Responses and the resulting `stopped` event are reported as observed evidence with the new stop generation.

### 6.5 Inspection with capability negotiation

- Stack frames, scopes and variables are read through the same bounded, paged calls the native Debugger view uses, with the agent's per-call and total output budgets.
- Capabilities are negotiated per adapter: the agent receives the adapter's capability summary (what it can read and how) and is refused, with a reason, what the adapter does not support. No emulation.
- **Verified adapter inspection policy (amendment 4).** DAP capability flags are not proof that reading is side-effect free. Sorite keeps a policy table, per adapter and version range, of the inspection requests verified (by a named test against the real adapter) not to evaluate getters or call functions, and the request options that make them so. Unknown adapters, unknown versions and unverified requests are refused with a reason. Unrelated capabilities are never treated as guarantees. Where the policy says a value needs code to run (getters, `toString`), the variable is returned unexpanded with `requires_function_evaluation`.
- Values pass the existing outbound redaction and secret detection before any sharing preview, and the run's sharing grant for the `Debugger` sensitivity must cover them.
- Read-only disassembly uses `debug_disassemble` for agent-owned sessions; instruction stepping is not included.

Execution control (6.4) and inspection (6.5) are implemented in AG-008, in normal sessions on Linux and Windows since 2026-12-22; AG-011 verified lldb-dap 18 and 22 for reads (threads, stack, scopes, variables); every other real adapter and version is refused. Evidence and limits: [AG-008](../../roadmap/agentic-operation-validation.md#ag-008) and [AG-011](../../roadmap/agentic-operation-validation.md#ag-011-adapters).

### 6.6 Prediction retrieval and comparison

- `prediction.compare` returns, for a stop: Sorite's deterministic prediction for the frame (Phase 3 020, ADR 0023), the observed values at that stop, and a **core-computed comparison** per variable: `agrees`, `differs (predicted, observed)`, `predicted_unknown`, `not_observed`.
- The model does not compute agreement; it receives the core's result. A divergence is a fact about the run, not a diagnosis.

Implemented in AG-009, in normal sessions on Linux and Windows since 2026-12-22 (`sorite.debug_predict`, `sorite.debug_compare`); how the comparison decides each variable: [AG-009 ledger](../../roadmap/agentic-operation-validation.md#ag-009).

### 6.7 Termination and cleanup of agent-owned sessions

- `debug.terminate` stops an agent-owned session: `disconnect` with `terminateDebuggee: true` only when the agent launched the debuggee, then supervisor termination of the process tree it owns after a grace period.
- Never by process id; never a session, process or terminal the agent does not own.

### 6.8 Evidence, diagnosis and reviewed changes

Evidence is a typed record in the core, not prose:

| Kind | Source | Carries |
|---|---|---|
| **Observed** | Debugger stops and values, test results, profiler samples, compiler diagnostics, process exit codes | Subsystem, resource id, stop or run generation, time, value hash |
| **Predicted** | Sorite's deterministic prediction and static analysis | Method, language provider, revision of the source, `unknown` where it could not decide |
| **Hypothesis** | Model output | Run, turn, and the evidence ids it cites |

- A diagnosis is a structured report: a list of claims, each a hypothesis that cites evidence ids. The core resolves the citations; a claim citing no evidence, or evidence from a stale generation, is shown as unsupported.
- The interface renders the three kinds differently (shared tokens: observed, predicted, hypothesis roles; never colour alone), and never upgrades a hypothesis because it agrees with a prediction.
- A proposed fix is an ordinary reviewed proposal (Existing transaction engine) with the diagnosis attached. The agent cannot apply it.
- **Verification:** after the person applies a proposal (there is no scratch copy or shadow workspace in this proposal), the agent may run approved verification tests (`tests.run`) and re-run the approved debug configuration; results are observed evidence linked to the proposal.

Evidence records, diagnosis and fix proposals are implemented in AG-009, in normal sessions on Linux and Windows since 2026-12-22 ([ledger](../../roadmap/agentic-operation-validation.md#ag-009)); verification runs (`tests.run`) since AG-013: a test run started after the person applied a session's proposal lists that proposal in its results and evidence ([ledger](../../roadmap/agentic-operation-validation.md#ag-013)).

## 7. Ownership and cleanup

### 7.1 Owned resources

The agent session holds a ledger of every resource it created: debug sessions (and their children), agent breakpoints, supervisor process trees, test runs, profile captures, temporary files under the agent session's own temporary folder, and language-server holds taken for its sessions (ADR 0066).

### 7.2 Cleanup

Cleanup runs on Draining, deterministically, idempotently and boundedly (per-step deadline, then forced termination of owned processes after a grace period):

1. Refuse new agent work (already true in Draining).
2. Remove agent breakpoints; recompute and resend affected sources' sets to agent-owned sessions only.
3. Stop agent-owned debug sessions (children first), terminating debuggees the agent launched.
4. Stop agent-owned test runs and profile captures through their subsystems.
5. Release language-server holds.
6. Delete the agent session's temporary folder.
7. Seal the audit with the cleanup report (what was removed, what failed and why).

Invariants, each with a test:

- Cleanup **never** removes, disables or changes a person's breakpoint, configuration, session, run, terminal or file.
- Cleanup **never** terminates a process not in the agent session's ledger; termination is by supervisor ownership, never by process id or name.
- Cleanup after a crash: agent breakpoints and sessions are not persisted, so a restart has none; agent-owned processes are in supervisor-owned process groups or job objects and end with Sorite where the platform allows (recorded per platform).

### 7.3 Takeover

Takeover first freezes the agent (generation bump, no admission), then **reconciles** each transferred resource's actual state with its subsystem (threads and stop state, breakpoints the adapter verified, process liveness, in-flight operations), and only then changes the owner. From the start of takeover, no late cleanup step or stale operation may touch a resource being transferred. The person then receives the agent's debug sessions, runs and captures as their own (owner becomes the person; the agent's rights end at once). Agent breakpoints in those sessions are kept and relabelled "from agent session N", so the program's behaviour does not change under the person's hands; the person keeps or removes them. They are still never persisted unless the person converts one to an ordinary breakpoint.

### 7.4 As built (AG-005)

Cleanup runs in the owner loop's poll after the debugger, only while agent sessions exist, as bookkeeping plus non-blocking requests (a protocol stop, a signal to a process tree); the temporary folder is deleted on its own thread. Per-step deadline 5 s, then forced termination by holder; 2 s later a session still running is reported as a failure. Operations in flight at the deadline are settled as "outcome unknown" and shown to the person; an answer that arrives for an older generation, or after an interrupt, takeover or end, is never delivered to the agent. Takeover moves the holder of each live session and its adapter process tree to the person before the session ends. Evidence and platform limits: [AG-005 ledger](../../roadmap/agentic-operation-validation.md#ag-005).

## 8. Broader IDE orchestration

The same session model applies to other subsystems. Each row reuses that subsystem's existing commands, plans and providers; each action class is a separate charter opt-in.

| Subsystem | Agent reads (queries, under sharing) | Agent actions under a charter | Excluded or separately gated | Depends on |
|---|---|---|---|---|
| Testing | Discovered tests, results, failures, durations | Run approved test configurations or discovered tests within them; cancel own runs | Free-form test arguments; editing test configurations except by proposal | Phase 3 026 |
| Coverage | Coverage summary and per-file data of own and the person's runs | Run an approved configuration with coverage | Continuous testing toggles | Phase 3 027 |
| Profiling | Profile summaries, hot paths, flame graph data | Start a bounded capture of an approved configuration launched by the agent; stop own captures | Attaching a profiler to an existing process; system-wide profilers needing elevation | Phase 3 031 to 033; agents since AG-014 |
| Compiler listings and artifacts | Listings, disassembly, IL and bytecode views (read-only) | Produce a listing through an approved listing provider (ADR 0075) for an approved configuration's output | Running arbitrary listing tools | Phase 3 021 to 025 (done) |
| Language intelligence | Definitions, references, hierarchies, diagnostics, inspections (Existing) | Proposals: rename, code actions, format (Existing direction, ADR 0056) | Anything that writes without review | Existing, P4-033 |
| Version control | Status, diff, history, annotation (provider-neutral) | Proposals: staged change sets, commit messages | Commit, push, rebase, reset, checkout, stash drop, branch deletion | Existing, 036; change sets since AG-015 |
| Package management | Dependencies, versions, vulnerability information | Proposals: manifest edits | Install, update, publish, registry changes (person runs them after review) | Phase 3 028, 029 |
| Docker Services | Inventory, state, bounded logs of permitted connections (`Runtime` sensitivity) | Start, stop and restart containers or Compose services **created by an agent-owned approved configuration**, and only where the service operation permissions (ADR 0068) are also granted | Exec into containers; images, volumes and networks removal; registry login; remote endpoints (P4-039); any shared or pre-existing person's resource, never stopped or removed | DS queue, ADR 0067 to 0069 |
| Database tooling | Schema and metadata of an approved connection only | None | Query execution (even read-only) needs the database tooling approval and its own ADR | P4-028, P4-029 (gated) |
| HTTP client | Saved request definitions and past responses (redacted) | Send a saved request whose approval binds the actual destination (scheme, host, port, path), method, request content and the credentials it uses | Arbitrary URLs; redirects or endpoint changes that leave the approved destination (they end the call, never widen it); loopback is not treated as trusted on its own | Phase 3 034; agents since AG-017 (loopback of the agent's own launch only, each request approved) |
| Terminals and tasks | Bounded output of shared terminals (Existing) | Run an approved task (Existing, ADR 0026) | Shell input, new terminals, arbitrary commands | Existing |

**Existing policies stay (amendment 7).** Every row keeps its subsystem's own permission and execution policy; agent ownership and the charter are added on top and never replace it. Optional or gated rows (Docker Services, databases) never block approved work; their packages are deferred explicitly when their prerequisites are missing.

**Commands.** Agents still cannot run arbitrary commands (`AccessClass::Command` stays denied for agents). Instead, a command registration may declare an *agent operation* descriptor: its operation class, the resource it targets, and how ownership is checked. Only commands with a descriptor are reachable from an agent session, and only those whose class is in the charter. Purely presentational commands (layout, focus, scrolling, theme) never get a descriptor. A test enumerates every descriptor against the class table.

## 9. Integration with existing infrastructure

| Mechanism | Use |
|---|---|
| Capability registry (PF-009) | Agent debugging and orchestration tools are capability entries with JSON Schemas, classes assigned by the host, budgets and origin First party |
| Command registry | Agent operation descriptors on existing built-in commands (section 8); AG-004 gives them to pause, the three steps and stop, all on an owned session |
| Access check (ADR 0053) | The charter rule for `Caller::Agent` with a live agent session in the call context whose charter has the class and whose ledger owns the target; as built in AG-004 it runs inside the one check before the caller and root axes ([shared contracts](./shared-contracts.md#as-built-ag-004-agent-sessions)), and every class is still denied by policy until AG-006 |
| Provider registry (ADR 0051) | Debug providers, test providers, listing providers unchanged; capability negotiation comes from the providers' declared capabilities |
| Invalidations (ADR 0052) | `Invalidation::AgentSession` added; agent sessions observe `Debug`, `Tests` and others filtered by charter |
| Proposals and review | Unchanged |
| Run table and `AgentLimits` | Unchanged; the agent session is attached to a run |
| Process supervisor | `Owner` gains an agent-session attribution; termination by ownership |
| Interop seam (PF-015, F-2) | An external agent driver gets the same sessions after a real adapter ADR; all F-2 properties apply |
| Notifications and native UI | Agent session banner, charter dialog, takeover, audit view, agent breakpoint rendering: native, fixed first-party chrome (NF queue owns views). As built in AG-010: the status bar indicator, the charter dialog opened from the Agents window run card, the session part of that card (audit, evidence by kind, late results) and agent breakpoints as gutter diamonds and named Breakpoints rows ([ledger](../../roadmap/agentic-operation-validation.md#ag-010)) |

## 10. Performance and AI-disabled behaviour

- The agent session subsystem is created lazily on the first approved charter; with AI disabled it is never created and its registry entries are not registered (the AI host registers them).
- The breakpoint merge for agent breakpoints is a branch on an empty set when no agent session exists.
- The ownership tag on supervisor processes, debug sessions, test runs and profile captures is `ide_process::Holder` (`Person` by default, `AgentSession(id)`), kept beside `ide_process::Owner` (a struct naming the provider operation); a `Copy` enum, no allocation (AG-002).
- No timer, thread or poll: expiry is checked when an agent call is admitted and by the existing owner-thread clock tick used for run limits.
- Advisory budget: zero measurable change in idle memory, thread count and typing latency with AI disabled (recorded with the PF-016 benchmark set); with an agent session active, owner-thread work per agent call within the B-2 budget (10 % / 1 ms).

## 11. Non-goals

- No UI automation, simulated input, screen reading or accessibility-tree driving.
- No unrestricted command dispatch, shell, or arbitrary process start.
- No separate AI backend, AI-only state or shadow subsystem.
- No external AI protocol selection; no real external adapter.
- No remote targets (ADR 0057, P4-039).
- No automatic application of proposals, commits, pushes, installs or publishing.
- No change for the person's own debugging.

## Amendment 2026-12-24: external-agent MCP dogfooding pilot

External clients are drivers of the same run/session and capability dispatch, not first-party frontend callers. The [development pilot](./external-agent-dogfooding.md) reuses the same charter, ownership, operation classes, evidence, permission checks, budgets and cleanup. No generic UI input/command dispatch or automated approvals are authorised: optional bounded observation and narrow typed navigation of an isolated native development instance are proposed only for dogfooding, using classified capabilities. Existing agentic operation restrictions (including platform gates) apply. No production protocol or authority expansion is authorised.

## Agent builds {#agent-builds}

[ADR 0118](../../adr/0118-agent-builds-of-an-approved-program.md). Cargo only, on Linux and Windows, in product builds [since 2026-12-29](../../roadmap/agentic-operation-validation.md#ag-020-on). macOS product builds refuse it. A build runs with the person's rights: it is neither sandboxed nor hermetic.

![A build waiting on the session card: the command, the build script it runs, what offline does not mean, how many builds, and Approve Build and Decline](/img/docs/guides/ai/agent-build-dark.png)

| Part | Where |
|---|---|
| What a build runs, from files only | `LanguageProvider::agent_build` and `agent_tests` (contract 3.46, output folder 3.50, what a build explains 3.52, what no build can vouch for 3.53, the settings in force 3.54, the manifests of the packages it built 3.56, `ide-language-api/src/build_definition.rs`); Cargo in `extensions/languages/rust/src/` (`agent_build.rs`; what a script is compiled from: `script_sources.rs`; programs named in flags and variables: `cargo_programs.rs`; `vendored.rs`), MSBuild in `extensions/languages/dotnet/src/msbuild_files.rs` |
| What the approval is bound to | `ide-core/src/build_fingerprint.rs`: command, folder, variables (keyed digests), content of the definition's files, identity of the programs |
| Approvals, limits, results | `ide-core/src/agent_builds.rs` |
| Where it is built, and whether everything there is from that build | `ide-core/src/build_outputs.rs` |
| Whether a program is what its sources say | `ide-core/src/build_records.rs` |
| Start and end | The task runner (`ide-core/src/tasks.rs`) with the existing supervisor |

**Between the check and the start.** The plan is made again and compared right before the process starts, and once more, quickly, after the output folder was emptied: a plan that changed until then starts nothing. Another program can still change a file in the moment that follows. So right after the start Sorite looks again, first at the files it compared, at those that were not there and at the project's settings folders (`.cargo`), whose time also shows a file that came and went, then by making the whole plan once more. It stops the process tree if anything differs. It does the same when the run ended.

- **Stopped or not started** is the state `changed`, for a build and for a test run, also when the tests were quicker than the look that stops them.
- **Built** says only that the build tool succeeded. Whether the program is what was approved and is up to date is said apart, and is *not known* after any change during the build. A program in that state is not debugged as verified and proves nothing about a fix.
- **What a look right after the start can miss:** a file outside a settings folder that is gone again within milliseconds, a settings folder that came and went as a whole, and one above the project. A build then runs to its end; on Unix the time of the project's folder still keeps its program from counting as up to date. A test run compares no folders but the settings folders, because tests write files of their own. This is the limit of a build that is not sealed off. On Windows a program can also set the time of a file back.

**Sorite keeps nothing of an earlier build.** An agent run builds each project in a folder of its own below Sorite's cache (`ide-core/src/build_outputs.rs`), never in the person's `target/`, and the folder is emptied before each build. After the build every file in it must belong to a step Cargo says it carried out, and no file of the project may have been written meanwhile. Otherwise the program is *not known*. It always is when the project puts another program around the compiler, such as `sccache`, links with a program Sorite does not know, or names a folder for incremental results: each can bring back earlier results. The language provider knows the build tool's names (`BuildResults`, for Cargo `build_results.rs`). The debugger starts the program of that folder, after the project and the folder were looked at once more; while it runs, the folder stays. A program the person built is *not known* to an agent, because the person's builds do take over earlier results. Why, what it stops and what it costs: [ADR 0118](../../adr/0118-agent-builds-of-an-approved-program.md#reuse).

**Offline is not cut off.** `--frozen` keeps Cargo itself from the network and from the lock file. A build script or procedural macro is an ordinary program with the person's rights and can open connections. Sorite says so in the approval and never calls it isolation.

**Three states of a program.** *Up to date*: Sorite saw it built, and neither it nor anything it was built from changed since that build started. *Out of date*: something did, manifests and settings included, and in an agent's build a file in a folder that a build script named, or one that it named and that was not there and now is. In the person's builds such folders are not compared, and the program is *not known*. *Not known*: no record, the tool did not name its inputs, a build was stopped, something in the project or the output folder changed that the build tool does not account for, or the program is behind a link. Only the first lets a result name the applied proposals it includes, and only those whose text was on disk, as it was applied, from the start to the end, and whose files the build tool names for the program, or are manifests of packages it says it built, or settings that were in force: an unsaved, undone or changed one is not named. A folder that a script names says when the script runs again, not what it read there, so nothing in it counts for that. One with a file that the build tool did not name is listed under `not_named` with that file. It may be in the program or not: nobody said. An earlier proposal in the same file is named with a later one only while every line it wrote is there untouched; one that only removed lines cannot be followed and is not named (`ide-core/src/applied_changes.rs`). When the person's build had nothing to do, the tool says nothing about who made the program; Sorite vouches for it to the person only if it is the one Sorite saw being made, and never to an agent. A program the agent built and something else wrote since is not started.

**Agent test runs** are held to the same rules in every language: a form that installs nothing (`--frozen`, `--no-restore`, `--offline`, `-o`; a Gradle or Maven wrapper only when its tool is already there), and the build definition as it was when the session was approved. A change to it asks the person again. Projects and build files outside the project's folder that it imports, includes or refers to count too (MSBuild, Maven, Gradle), and one whose path Sorite cannot work out refuses the run, where the build file says that it is imported, applied or included. A CTest run starts programs built earlier, so it verifies no proposal.

What remains:

- A file that a .NET project imports from a restored package is compared; what that file imports in turn is not. NuGet checks a package when it unpacks it and trusts the folder afterwards, and so does Sorite.
- An MSBuild import that cannot be worked out is taken for a compared file whose path ends the same way, if there is one. A Gradle script applied by an expression without a text, such as a variable, is not seen.
- Libraries and headers in folders of the system are not compared. A folder of the project that a flag names for programs or libraries refuses the build; one that another variable names is compared file by file.
- A library outside the project that a build script links is not compared.
- **Agent test runs** still take over what lies in the person's `target/`. Another program that exchanges a compiled build script there has a test run start it, and Sorite does not notice.
- What an MSBuild `Exec` task starts is compared where the command names a file; a program found by name is not.
- Files a build script finds by itself, and the sources of downloaded packages in Cargo's cache, are not in the fingerprint. Cargo checks a package when it unpacks it and trusts the folder afterwards, and so does Sorite.
- Programs a script starts by name are found on the `PATH` it gets. The path is part of the approval, the programs behind it are not.
