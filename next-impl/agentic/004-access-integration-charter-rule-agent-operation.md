# AG-004 — Access integration: charter rule, agent operation descriptors, bypass tests

**Task identifier:** AG-004. **Queue:** agentic operation, Stage A. **Priority:** P1.

## Objective

Teach the access check about agent sessions and agent operation descriptors, with every agent debugger class still denied.

## Relevant architectural context

Plan: /docs/docs/roadmap/agentic-operation.md. Specification: /docs/docs/architecture/platform/agentic-operation.md. Threat model: /docs/docs/roadmap/agentic-operation-security.md. Owner decision 2026-12-12 (plan section Owner decision, D1 to D12 and security amendments 1 to 7) binds this package. ADR 0076 accepted in principle; ADR 0077 direction accepted in principle; formal acceptance and the access-policy decision at AG-006; agentic debugging in normal sessions only after AG-012. Builds on ADRs 0023, 0026, 0051 to 0054, 0056, 0057, 0063, 0066 and the F-2 amendment of 036.

## Dependencies and prerequisites

- AG-003.

## Existing implementation to inspect or reuse

- access.rs caller_rule and decision table tests
- commands.rs registration
- capabilities.rs registry and CallerLimits
- ADR 0053 call context

## Functional requirements

- Operation classes of spec section 5 defined in ide-contracts as an additive, versioned vocabulary under Privilege::DebuggerControl and others.
- Rule AllowCharter: agent caller with a live session in the host-built call context, class in charter, target in scope, owned for state-changing operations, generation current, budget available.
- Agent operation descriptor on command registration (class, target, ownership check); commands without one stay denied to agents; presentational commands never get one.
- Audit written inside the access check for admitted, refused, stale and cancelled calls.
- Call context (caller, charter, ownership, generation) propagated through every nested subsystem call; a nested call without it is refused.
- Existing agent tools, run_task included, admitted inside an agent session only through the charter; outside one they keep today's per-run approval.
- Configuration fingerprint computed over effective execution inputs (compound components, inherited settings, resolved toolchain and target, environment names, folder, program) and revalidated immediately before execution.
- Debugger classes for agents remain DENIED in this package (policy switch is AG-006).

## Architectural and integration requirements

- One access check; no handler-level authorisation for agents.

## Performance and resource requirements

- Nothing is created, registered, polled or timed while AI is disabled or no agent session exists; no new start-up work.
- Owner-thread work per agent call is bounded bookkeeping; adapters, processes and network run off the owner thread (F-2).
- Every queue, ledger, audit buffer and output has a stated bound and overload behaviour.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Caller, agent session, generation and class are established by the host, never by request data, model output or protocol messages.
- An agent changes only resources its session owns; cleanup never touches a person-owned breakpoint, session, run, terminal, process or file.
- Changes to code are reviewed proposals only; no unreviewed write.
- Caller, charter restrictions, ownership and generation are carried through every nested subsystem call; no existing agent tool (run_task included) is a path around the charter (amendment 3).
- Until AG-012 acceptance, agent debugger access is reachable only from controlled implementation and test paths that release builds cannot enable (amendment 2).
- Values leaving the computer stay governed by the existing sharing grants, sealed previews and redaction.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners, virtual machines or physical machines; never claim an unexercised platform. Process-tree limits and crash cleanup are recorded per platform (ADR 0064 E-02 status).

## Exclusions and scope boundaries

- No UI automation, simulated input, unrestricted command dispatch, shell, or AI-specific backend.
- No expression or function evaluation (including breakpoint conditions, expression hit conditions and interpolated logpoints), attach, sensitive memory reads, or runtime memory modification for agents.
- No implementation before the approved placement (start of Phase 4, after Phase 3 039).
- No external AI protocol, real external adapter or remote target.

## Required automated and manual tests

- Decision table: caller x charter x class x ownership x generation x budget x trust x epoch.
- Forged and replayed context, nested calls dropping context, confused-deputy through a first-party command, a tool result naming another tool.
- Enumerate every descriptor against the class table.
- Alternative-path tests for every existing agent tool from the AG-001 inventory.
- Effective-fingerprint drift tests: inherited setting, compound component, toolchain and target changed between approval and execution.
- Existing deny test for agent DebuggerControl unchanged and green.
- AI disabled: no agent registry entries; idle memory and threads unchanged against the AG-001 baseline.

## Completion

Run the checks the CI strategy selects for the changed crates, record commands, outcomes and limitations in the ledger section for this package, update canonical documentation, and delete this file in the same commit (`agentic(AG-004): ...`).

## Amendment 2026-12-18 (AG-001 findings)

- The debugger's methods on `Ide` do not call the access check today, and no subsystem requests `Privilege::DebuggerControl`. Every agent debugger operation added here must pass `Ide::check` with its ADR 0077 class, and the alternative-path tests must assert that no existing tool, workflow or command reaches a debugger method (ledger: /docs/docs/roadmap/agentic-operation-validation.md#ag-001-section-3).
- `call_external_tool` is checked only as a content query and the tool runs in its adapter. Inside an agent session, external tools are refused until a real adapter is separately approved (D11, F-2).
- `sorite.run_task` is the only existing execution path an agent has (`Privileged(Process)`, confirmed per call); inside an agent session it is admitted only through the charter.
