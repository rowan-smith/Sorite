---
title: Agentic IDE operation and debugging plan
sidebar_label: Agentic operation plan
---

# Agentic IDE operation and debugging: plan

:::caution[Status: proposed, planning only]

Requested by the owner on 2026-12-11 and prepared for review. Nothing is implemented, no queue is started, Phase 3 036 is unchanged and the current implementation queues are not interrupted. **AI control of the debugger stays excluded** until the owner approves [ADR 0077](../adr/0077-controlled-agentic-debugging.md) and its model; even then the access rule changes only at the AG-006 checkpoint.

:::

| Document | What it holds |
|---|---|
| [Agentic operation](../architecture/platform/agentic-operation.md) | Architecture: agent sessions, operation classes, agentic debugging, ownership and cleanup, evidence, broader orchestration |
| [Security assessment](./agentic-operation-security.md) | Assets, trust boundaries, threats T1 to T16, excluded capabilities, mandatory tests |
| [ADR 0076](../adr/0076-bounded-agent-sessions.md) (proposed) | Bounded agent sessions |
| [ADR 0077](../adr/0077-controlled-agentic-debugging.md) (proposed) | Controlled agentic debugging, replacing the blanket exclusion once approved |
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

- The exclusion is enforced in one place, `caller_rule` in `ide-core/src/access.rs`, with a test that asserts agents are denied every privileged class except `Process`. Changing policy is a small, testable change; the work is in everything that must exist first.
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
