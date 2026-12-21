---
title: Agentic IDE operation and debugging plan
sidebar_label: Agentic operation plan
---

# Agentic IDE operation and debugging: plan

:::caution[Status: approved 2026-12-12, not implemented]

Requested by the owner on 2026-12-11; **approved on 2026-12-12** with placement option A, decisions D1 to D12 with clarifications, and security amendments 1 to 7 ([owner decision](#owner-decision-2026-12-12)). Nothing is implemented and no implementation begins before the approved placement (start of Phase 4). Phase 3 036 is unchanged and the current queues are not interrupted. **AI control of the debugger stays excluded** until the access-policy decision at AG-006, and agentic debugging reaches normal sessions only after AG-011 validation, the owner's acceptance of containment at AG-012 and a **separate** owner decision authorising normal sessions. Containment was accepted on 2026-12-21; normal-session use is not yet authorised ([AG-012 acceptance](./agentic-operation-validation.md#ag-012-acceptance)).

:::

| Document | What it holds |
|---|---|
| [Agentic operation](../architecture/platform/agentic-operation.md) | Architecture: agent sessions, operation classes, agentic debugging, ownership and cleanup, evidence, broader orchestration |
| [Security assessment](./agentic-operation-security.md) | Assets, trust boundaries, threats T1 to T16, excluded capabilities, mandatory tests |
| [ADR 0076](../adr/0076-bounded-agent-sessions.md) (accepted in principle) | Bounded agent sessions |
| [ADR 0077](../adr/0077-controlled-agentic-debugging.md) (direction accepted in principle) | Controlled agentic debugging, replacing the blanket exclusion only at AG-006 |
| `/next-impl/agentic/` | Implementation packages AG-001 to AG-019 |

## 1. The ask, and how it maps

| Owner requirement | Where |
|---|---|
| Revisit the debugger-control prohibition through a proposed ADR; keep it until approval | ADR 0077, decision 9; prohibition untouched in code and docs |
| Agentic debugging: launch approved configurations, agent breakpoints, execution control, negotiated inspection, prediction comparison, read-only disassembly, controlled termination, evidence-based diagnosis, reviewed changes, verification tests | Spec section 6; ADR 0077 decisions 1 to 8 |
| Evaluation, function evaluation, attach, sensitive memory: separate consideration; memory modification prohibited | Spec section 5; ADR 0077 decisions 5 and 6 |
| Bounded sessions: scope, classes, budgets, ownership, interruption, takeover, cancellation, revocation, generations, audit, safe cleanup | Spec section 4 and 7; ADR 0076 |
| Observed vs predicted vs hypothesis | Spec section 6.8 |
| Broader orchestration across tests, coverage, profiling, listings, artifacts, language intelligence, VCS, packages, Docker Services, databases, HTTP client | Spec section 8 |
| Reuse capability, command, permission, provider infrastructure; no UI automation, no unrestricted dispatch, no AI-specific backend; same authoritative state | Spec sections 2, 8 and 9 |
| AI-disabled Sorite keeps everything with no agent overhead | Spec section 10; AG-004, AG-011 tests |
| Placement relative to 036 and Phase 4 without expanding 036 | Section 3 below |

## 2. Findings from the code (2026-12-11, 9bf766b)

- The exclusion is enforced in one place, `caller_rule` in `ide-core/src/access.rs`, with a test that asserts agents are denied every privileged class except `Process`. Changing policy is a small, testable change; the work is in everything that must exist first. *(AG-001, 2026-12-18: only half true. No subsystem requests `DebuggerControl` and the debugger's methods skip the access check; agents are kept out because nothing exposes those methods to them. AG-004 adds the check; see the [validation ledger](./agentic-operation-validation.md#ag-001-section-3).)*
- `ide_core::debug` operations act on the **focused** session. Agent operations need session-addressed forms that never move focus (AG-002). This refactor is also useful for the person's multi-session work.
- `BreakpointStore` has no owner and persists everything; agent breakpoints need a separate, never-persisted layer in the debugger subsystem (AG-002, AG-008).
- `ide-process` already attributes processes to an `Owner`; an agent-session owner fits it.
- `Caller::Agent` carries run, provider and model; the agent session belongs in the host-built call context (ADR 0053), not in `Caller` fields.
- `AgentLimits` covers the model side only; IDE-side budgets are new.
- `Privilege::DebuggerControl` is a single class; ADR 0077 subdivides it for agents.

## 3. Placement

**036 stays as it is.** It already requires an agent caller, restrictions through nested calls, reviewed writes and "never controls the debugger"; nothing here needs it to change. One dependency runs the other way: agent sessions need 036's model picker, credential store and AI tool window.

Phase 3 is now between the EM Stage A checkpoint and 026. Packages 026 (tests), 027 (coverage), 029 (packages), 031 to 033 (profiling) and 034 (HTTP) create subsystems the broader orchestration would use.

| Option | What happens | Trade-off |
|---|---|---|
| **A. Own queue at the start of Phase 4 (recommended)** | Stage A (AG-001 to AG-006) and Stage B (AG-007 to AG-012) run after Phase 3's 039 acceptance, before P4-026, P4-027, P4-033 and P4-034, which then build on them. Stage C packages run as their subsystems exist (Phase 3 subsystems at once; Docker Services after DS, databases after P4-028/029 approval). | No disruption to Phase 3 or distribution; agentic debugging arrives a phase later |
| B. Between 036 and 037 | Stage A and B inserted after the 036 checkpoint | Earlier, but delays hosted Git, distribution and Phase 3 acceptance; expands Phase 3 |
| C. Fold into 036 | 036 grows to include sessions and debugging | Fastest path to a demo; turns an already large package into the riskiest one in Phase 3; needs an explicit scope decision |
| D. After Phase 4 | Wait for P4-034 | Least risk; P4-033/034 would be designed without it and revisited |

Only one preparatory item could land earlier at no risk, **if the owner wants it**: AG-002's session-addressed debugger refactor (no agent exposure, no policy change). It is listed under option A and needs the Phase 3 queue owner's agreement on timing, since that owner holds the core crates.

## 4. Stages and checkpoints

```mermaid
flowchart LR
  A[Stage A: sessions, ownership, access, cleanup<br/>AG-001 to AG-005] --> CA{AG-006 owner checkpoint:<br/>accept ADR 0076 and 0077?}
  CA -- approved --> B[Stage B: agentic debugging<br/>AG-007 to AG-011]
  B --> CB{AG-012 checkpoint}
  CB --> C[Stage C: orchestration per subsystem<br/>AG-013 to AG-018]
  C --> CF{AG-019 final checkpoint}
```

- **Stage A** builds the agent session subsystem, ownership tags, the session-addressed debugger, the charter contract and dialog contract, budgets, generations, audit and cleanup, with every agent debugger class still denied. Proven with synthetic agents and the fake debug adapter.
- **AG-006** is where the owner decides whether ADR 0077 is accepted. Only then does the access rule change, in the same commit that updates ADRs 0026 and 0056, the AI platform and debugging pages and the affected packages.
- **Stage B** delivers agentic debugging end to end, native views included (coordinated with the NF queue), with the security review.
- **Stage C** adds the other subsystems one package at a time; database and remote work stay gated.

## 5. Owner decisions

| # | Decision | Recommendation |
|---|---|---|
| D1 | Placement | Option A; AG-002 refactor early only if the Phase 3 owner agrees |
| D2 | Accept ADR 0076 (agent sessions) in principle | Accept in principle now; formal acceptance at AG-006 |
| D3 | Accept ADR 0077's direction (classes, allow-list, exclusions) | Accept direction now; prohibition removed only at AG-006 |
| D4 | Agent live debug sessions | One of the four, so the person always has three |
| D5 | A breakpoint the person removes | The agent cannot re-add it in that session |
| D6 | Audit retention | Metadata kept 30 days and 256 sessions per workspace; values not recorded unless opted in per session |
| D7 | Reading the person's own sessions | Allowed only with `debug.observe.user` and the existing share grant; never control |
| D8 | Takeover | Sessions transfer to the person; agent breakpoints stay, relabelled, never persisted unless converted |
| D9 | Default budgets | As in spec section 4.4 (30 minutes, 500 operations, 16 breakpoints, 10 launches) |
| D10 | Standing charters | None; one charter per agent run, no reuse across runs |
| D11 | External agents | Eligible for agent sessions only after a real adapter is separately approved (F-2) |
| D12 | Stage C scope | Testing, coverage, profiling (own launches only), listings, language intelligence, VCS and package proposals, HTTP to loopback of agent-launched configurations, Docker Services lifecycle of agent-created services only; databases read-only metadata, query execution gated |

## 6. Performance and the AI-disabled guarantee

The agent session subsystem is created only on an approved charter, its registry entries are registered by the AI host only when AI is enabled, and the debugger's agent layer is an empty-set branch otherwise. AG-004 and AG-011 measure idle memory, threads and typing latency with AI disabled, and with an agent session active, against the PF-016 benchmark set (advisory, recorded with environment).

## 7. What this plan does not do

No implementation, no change to the access rule, no change to 036 or any running queue, no external AI protocol, no remote targets, no new process boundary, no UI automation.

## Owner decision (2026-12-12)

The owner approved option A, the consolidation of the planning branch onto `claude/project-thread-yyz7ay`, and D1 to D12 with these clarifications:

| # | Owner's clarification |
|---|---|
| D1 | Option A. Stages A and B at the start of Phase 4, after Phase 3 039 and before P4-026, P4-027, P4-033 and P4-034. 036 unchanged. AG-002's refactor may land earlier only with the Phase 3 queue owner's agreement, without agent access or a security policy change. |
| D2 | ADR 0076 accepted in principle; formal acceptance at AG-006. |
| D3 | ADR 0077's direction accepted in principle, subject to the security amendments. |
| D4 | One live agent-owned debug session **globally**, including child sessions and concurrent agents. |
| D5 | An agent cannot recreate a breakpoint the person removed in that session, including at equivalent locations. |
| D6 | 30 days and 256 sessions, with explicit per-session and aggregate storage limits; no recorded runtime values by default. |
| D7 | The person's sessions may be observed only with explicit session-scoped permission; never controlled by an agent. |
| D8 | Takeover approved, keeping clearly labelled temporary breakpoints. |
| D9 | Default budgets accepted provisionally; aggregate limits across concurrent agents; monotonic elapsed time. |
| D10 | No standing or reusable charters initially. |
| D11 | External agents gated on separate adapter approval and F-2 compliance. |
| D12 | Stage C scope approved, subject to subsystem-specific permissions and the amendments. |

**Security amendments**, applied to ADRs 0076 and 0077, the specification, the security assessment (T17 to T23, tests 11 to 18) and the packages:

1. **Breakpoint expression evaluation.** Unconditional source and function breakpoints and validated numeric hit counts only; anything that evaluates expressions needs the expression-evaluation approval; the person's conditional breakpoints are considered explicitly (withheld from agent-owned sessions by default).
2. **Policy versus feature enablement.** AG-006 is the formal architecture and access-policy decision; agentic debugging is not available in normal sessions before AG-011 validation, AG-012 acceptance of containment and a separate owner decision that authorises normal sessions; before that, controlled implementation and test paths only.
3. **Authorisation.** Caller, charter, ownership and generation through nested calls; no path around the charter through existing tools such as `run_task`; fingerprints over effective execution inputs, revalidated immediately before execution.
4. **Adapter inspection.** An explicitly verified adapter capability policy; unsafe or unknown inspection refused; unrelated capabilities never treated as guarantees.
5. **Interruption and takeover.** Request cancellation distinct from effect cancellation; dispatched operations accounted for; state reconciled before ownership transfer; no late cleanup or stale operation on transferred resources.
6. **Global budgets and audit.** Aggregate limits across sessions, children, processes, pending operations and audit storage; refused-operation flooding bounded; audit overload fails safe and visibly; private storage; no secrets or values by default; metadata distinguished from runtime evidence.
7. **Broader orchestration.** Existing subsystem policies preserved; HTTP approval binds destination, method, content and credentials, loopback alone is not a trust boundary, redirects and endpoint changes never widen; Docker needs ownership and the service operation permission and never terminates shared or pre-existing resources; databases metadata-only; optional and gated packages never block approved work.

Engineering requirements: shared capability architecture, lazy activation, bounded asynchronous execution, reviewed code changes, the AI-disabled resource guarantee; the agent is a first-class consumer of Sorite's existing intelligence, not a separate backend.

### Placement in the programme

| Point in `next-impl/phase-4/README.md` | Agentic packages | Notes |
|---|---|---|
| After P4-001 (Phase 3 reconciliation), before P4-002 | Stage A: AG-001 to AG-006; Stage B: AG-007 to AG-012 | Stops at AG-006 and AG-012. While a stop waits, P4-002 to P4-025 may continue; P4-026, P4-027, P4-033 and P4-034 wait for AG-012 (or the owner's decision to proceed without it). |
| After the P4-034 checkpoint | AG-013, AG-014, AG-015, AG-017 | Subsystems exist since Phase 3 (026 to 034, 036). |
| After DS Stages B and C (DS-016) | AG-016 | Deferred with a blocker note if DS is not there. |
| Before P4-040 (after DS Stages D and E) | AG-018, only if database tooling is approved and P4-029 is complete | Otherwise deferred explicitly. |
| Before P4-040, after AG-018 | AG-019 | Gated or optional packages unfinished here move behind P4-043 with the owner's agreement; they never block P4-040 to P4-043. |

### Reconciliation with other queues

| Queue | Relationship | Ownership |
|---|---|---|
| Phase 3 | 036 unchanged; agent sessions need its model picker, credential store and AI tool window. AG-002 may land earlier only with the Phase 3 queue owner's agreement, with no agent access and no policy change. | Phase 3 queue owner holds the core crates until Phase 3 ends |
| Phase 4 | P4-026 and P4-027 build on the session-addressed debugger and the evidence model; P4-033 and P4-034 consume agent sessions and evidence records rather than defining their own; P4-040 and P4-041 include agentic operation in reliability and security reviews. Amendment sections added to those packages. | Phase 4 queue owner runs the AG packages |
| Extension management | Disabling the AI extension kind (EM-011) ends every agent session through AG-005 cleanup; the EM disable contract (EM-008) treats agent-owned resources like any other owned operation. | EM owner; no change to EM order |
| Docker Services | AG-016 needs DS-016 and ADR 0068 permissions; DS's "AI execution off unless approved" holds until AG-016 is accepted. | DS owner |
| Unsafe policy | Supervisor process-tree limits on Windows depend on register entry E-02 (UP-004); where it is not in place, AG-005 records the limitation instead of adding `unsafe`. No new exception is requested. | Unsafe policy owner |
| Native frontend | NF-020 (AI views) keeps "no debugger control by AI". Agent session views (AG-010) are built on the unified shell in Phase 4; if the NF queue is still running, AG-010 is coordinated with its owner. | NF owner for shell and components |
