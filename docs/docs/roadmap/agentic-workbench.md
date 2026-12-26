---
title: Unified agentic workbench plan
sidebar_label: Agentic workbench plan
---

# Unified agentic workbench: plan

:::info[Status: implemented, final checkpoint reported]

Requested by the owner on 2026-12-12 ("Proposal: Unified Agentic Workbench") and **approved the same day as recommended**, decisions D1 to D11 included ([owner decision](#owner-decision-2026-12-12)). ADRs 0080 to 0082 were accepted in principle, then formally accepted at AW-010 on 2026-12-19 ([checkpoint](./agentic-workbench-validation.md#aw-010)). All packages are built and traced in [AW-014](./agentic-workbench-validation.md#aw-014). The text below is the plan as approved. No change to accepted access policies, no extension runtime, no frontend architecture change and no change to running queues. The amendments of section 6 are applied.

:::

| Document | What it holds |
|---|---|
| [Specification](../architecture/platform/agentic-workbench.md) | Entities, lifecycles, views, contribution mechanisms, extension boundary, capability integration, provenance, performance |
| [Security and performance assessment](./agentic-workbench-assessment.md) | Threats W1 to W14, mandatory tests, performance risks and the measurement plan |
| [ADR 0080](../adr/0080-workbench-tab-types-and-generic-surface-contributions.md) (accepted in principle) | Workspace tab types, lazy restoration, subject contexts, view badges, structured progress |
| [ADR 0081](../adr/0081-conversations-agent-runs-and-execution-authority.md) (accepted in principle) | Conversations, agent runs and execution authority |
| [ADR 0082](../adr/0082-sorite-ai-bundled-extension.md) (accepted in principle) | Sorite AI as a bundled first-party extension |
| `/next-impl/agentic-workbench/` | Packages AW-001 to AW-014 |

## 1. Summary and recommendation

- **Build on what is approved.** Agent runs, agent sessions, charters, ownership, budgets, audit and cleanup come from the agentic operation plan (AG-001 to AG-019). This proposal adds a persistent **conversation** record, three views and four generic workbench mechanisms.
- **Generic first.** The only new infrastructure is generic: contributed tab types with lazy restoration, subject contexts for context actions, view badges and step progress (ADR 0080). A synthetic non-AI consumer proves each one.
- **Sorite AI is a bundled extension over compiled-in code** (ADR 0082). Moving the AI engine into an extension crate is not possible under ADR 0078 without new public contracts, and is not needed for genuine disable.
- **A separate, small queue is justified** (14 packages), because the work spans the workbench, the AI host and three views and has its own checkpoints. Where an existing package already owns a piece, the plan amends that package instead (section 6).
- **Placement: Phase 4, interleaved with the AG queue.** Generic mechanisms early in Phase 4; functional views after AG Stage A; engineering integration after P4-034; packaging with EM-011; validation before P4-040; workloads in Phase 4H; polish and presets in Phase 5. Nothing changes in Phase 3, 036 or the NF queue now.

## 2. Audit of the current implementation

Read on 2026-12-12 at `claude/project-thread-yyz7ay` 2eb75cf (modularisation M6) and `claude/project-thread-i1tcbp` 2c970ba (NF-020 in progress).

### 2.1 AI today

| Area | Finding | Where |
|---|---|---|
| AI session | One `AiSession` per window: one `Chat`, one `Agent { run: Option<AgentRun> }`, a `Runs` state machine shared by chat, workflows, edits, inline and agents, bounded outputs | `crates/ide-core/src/ai_session.rs` |
| History | One `Conversation` (bounded turns and bytes) loaded from and saved to a single private file, **only when `[ai] keep_history` is on (default off)** | `ai_session.rs` `load_history`; `config.rs` `load_ai_history`, `save_ai_history`, default `keep_history: false` |
| Agent | `AgentRun` with objective, model-side `AgentLimits`, plan approval, task approvals, one in-flight tool call, activity and tool audit | `crates/ide-ai/src/agent.rs` |
| Native AI view | NF-020 (in progress): right-bar "AI Assistant" view `ai` with Chat and Agent tabs, transcripts laid out by the editor view, first-party confirmations, links only to non-secret files in the core's file list; bounds `MAX_TURNS` 200, `MAX_ACTIVITY` 300 | `crates/ide-workbench/src/model/ai.rs` (i1tcbp) |
| Agent authority | ADR 0076/0077 accepted in principle; agent session subsystem not built (AG-003); AI debugger control excluded in `caller_rule` until AG-006 | `crates/ide-core/src/access.rs`; agentic plan |
| Model providers | Provider kinds registered unconditionally; become bundled extensions binding `sorite.ai.models` at EM-011 | `crates/ide-ai/src/providers.rs`; EM-011 |

### 2.2 Workbench and contribution contracts

| Mechanism | Finding | Where |
|---|---|---|
| Views and docks | Presentation registry: `ViewDescriptor` (`default_dock` left, right, bottom; `BuiltIn`, `Declarative`, `Isolated` refused; `when`; `refresh_on`; origin), `ActivityDescriptor`; bounded per origin | `crates/ide-core/src/presentation.rs` |
| Native view placement | Static `VIEWS` table (an adapter until NF-022 reads the registry); lazy `ViewSet`, hidden views do no work; layout per workspace (`docks`, `order`, `bar`, `options`, `zen`) | `crates/ide-workbench/src/model/views.rs`, `shell.rs`; `ide_core::config::WorkbenchLayout` |
| Editor-area tabs | `TabKey` closed enum: `Document`, `Artifact`, `Comparison`, `History`; generic `Groups<K>` already handles split, move and close | `shell.rs`, `tabs.rs` |
| Restoration | Docks and view options restored; **editor groups and tabs are not**; session restore is P4-010 | `WorkbenchLayout`; P4-010 |
| Commands | Core command registry; contexts `Workspace`, `Trusted`, `Editor`, `Selection`, `ExplorerFile`, `ExplorerFolder`; menus are model state over command ids | `crates/ide-extensions/src/manifest.rs`; `model/menus.rs` |
| Manifests | `[[contributes.views]]` not yet accepted (unknown field until P4-035); `ui.customView` reserved | `manifest.rs`; extension platform spec |
| Settings | Declarative extension settings (ADR 0074, EM-004A); settings sections in the registry | ADR 0074 |
| Status bar | `StatusItemDescriptor`; reserved ids `sorite.status.trust`, `.sharing`, `.ai_approval`, `.attribution` | `presentation.rs` |
| Notifications and progress | Core notifications with `NotificationProgress` (fraction, cancellable) and a notification centre (UI-006); no step lists; no view badges | `crates/ide-core/src/notifications.rs`; `model/notifications.rs` |
| Proposals | One lifecycle; submission as data checked against base revisions and file versions; only the person approves; bounded per caller | `crates/ide-core/src/proposals.rs` |
| Worktrees | Git provider lists worktrees; no provider-neutral isolated working copy capability | `extensions/version-control/git`; `ide-vcs` |

### 2.3 Decisions this proposal must respect

ADR 0044 (native workbench), 0051 to 0054 (registries, invalidations, caller identity, subsystems), 0055 (no isolated surfaces without a boundary), 0056 (AI platform, no protocol chosen), 0058 (proposals), 0064 (unsafe policy), 0071 and 0072 (bundled extensions, disable contract), 0074 (extension settings), 0076 and 0077 (agent sessions, agentic debugging; exclusion until AG-006), 0078 (extension source layout and dependency boundary), the unified UI rules (U4, U6, U11, U13, U16, U17) and the F-2 amendment (no AI work blocks the owner thread).

## 3. Gaps

| # | Gap | Resolution |
|---|---|---|
| G1 | No contributed editor-area tab types | ADR 0080, AW-002 |
| G2 | No tab restoration; no lazy restoration of non-file tabs | ADR 0080, P4-010 amendment |
| G3 | No context actions on symbols, diagnostics, tests, changes, frames | ADR 0080, AW-003 |
| G4 | No view badges; no step progress | ADR 0080, AW-003 |
| G5 | One conversation, opt-in history, one agent run | ADR 0081, AW-005, AW-006 |
| G6 | No relation between history, runs and authority | ADR 0081 |
| G7 | AI is not an extension record; AI-off is a setting | ADR 0082, AW-004, EM-011 amendment |
| G8 | Views for Sessions, conversations and Agents | AW-007 to AW-009 (AG-010 hosted in AW-009) |
| G9 | Provenance taxonomy spread over three sources | Specification section 9; AW-011 |
| G10 | No measurements of agentic workloads | AW-013; Phase 4H amendments |

## 4. Placement

```mermaid
flowchart LR
  P3[Phase 3: this plan only<br/>no queue change] --> P41[P4-001]
  P41 --> AW1[AW-001 to AW-003<br/>generic mechanisms]
  P41 --> AGA[AG Stage A<br/>AG-001 to AG-006]
  AW1 --> P410[P4-010 restores<br/>contributed tabs]
  AGA --> AW5[AW-004 to AW-009<br/>store, runs, views]
  AW5 --> AWC{AW-010 checkpoint}
  AWC --> P434[P4-033, P4-034]
  P434 --> AW11[AW-011, AW-012]
  AW11 --> EM[EM-011 packages sorite.ai]
  EM --> AW13[AW-013 validation, AW-014 checkpoint]
  AW13 --> P440[P4-040]
```

| Point in `next-impl/phase-4/README.md` | AW packages | Why there |
|---|---|---|
| After P4-001, alongside AG Stage A | AW-001 to AW-003 | Generic, AI-free; P4-010 needs AW-002's descriptor |
| After AG-006 (checkpoint A accepted) | AW-004 to AW-009 | Runs need the agent session subsystem, cleanup and revocation (AG-003 to AG-005); AW-009 hosts AG-010's controls |
| Before P4-033 | AW-010 checkpoint (STOP) | Functional Sessions, conversation tabs and Agents views in Phase 4, as requested |
| After the P4-034 checkpoint, with AG Stage C | AW-011, AW-012 | Needs the index-backed context and evidence workflows |
| With EM-011 | (EM-011 amended) | Packaging as `sorite.ai`; disable contract exists from EM-008 |
| Before P4-040, after AG-019 | AW-013, AW-014 checkpoint (STOP) | Validation feeds the Phase 4 reliability and security reviews |
| Phase 4H | P4H-007, 009, 010, 017 amended | Agentic workloads in the optimisation programme |
| Phase 5 | P5-005, 016, 017, 018 amended | Refinement, accessibility, presets; not first implementation |

**Phase 3 now.** No package is expanded or interrupted. The only Phase 3 output is this plan. NF-020 continues as specified; its AI Assistant view is replaced at AW-009 (decision D3). NF-022 continues as specified; it already moves views onto the registry, which ADR 0080 extends later.

### 4.1 Alternatives

| Option | Effect | Trade-off |
|---|---|---|
| **A. Phase 4 interleaved (recommended)** | As above | Functional views mid Phase 4; no Phase 3 change |
| B. Generic mechanisms in NF-022 now | ADR 0080 built during Phase 3 by the NF queue | Earlier reuse by DS and databases; expands an active package and needs the NF owner's capacity |
| C. All after P4-034 | Views built once with full integration | Functional views arrive late; P4-033/034 designed without conversation tabs |
| D. Fold into AG-010 | Agents and conversations as part of agentic debugging views | Couples the workbench to the debugging checkpoint; AG-010 grows sharply |

## 5. Dependency ordering

| Package | Depends on |
|---|---|
| AW-001 Reconcile | P4-001; NF-020, NF-022 complete; 036 complete |
| AW-002 Tab types | AW-001 |
| AW-003 Subjects, badges, step progress | AW-002; UI-006 |
| AW-004 Sorite AI contributions (pre-EM) | AW-002, AW-003 |
| AW-005 Conversation store | AW-001; 036 credential store and picker |
| AW-006 Run set and concurrency | AW-005; AG-003 to AG-006 |
| AW-007 Sessions window | AW-004, AW-005 |
| AW-008 Conversation tab | AW-004, AW-005, AW-006; P4-010 restoration |
| AW-009 Agents window and NF-020 disposition | AW-006; AG-010 (or hosted with it) |
| AW-010 Checkpoint A | AW-002 to AW-009 |
| AW-011 Engineering integration and provenance | AW-010; P4-033, P4-034; AG-013 to AG-015 as available |
| AW-012 Concurrency, conflicts and worktree evaluation | AW-010; AG-012 |
| AW-013 Performance and resource validation | AW-011, AW-012; EM-011 |
| AW-014 Final checkpoint | AW-013; AG-019 |

## 6. Amendments to existing packages (applied 2026-12-12)

| Package | Proposed amendment |
|---|---|
| AG-003 | Agent session attaches to a run in the bounded run set (ADR 0081); `RunId` carries the conversation id as metadata only |
| AG-005 | Cleanup on view close is never triggered; shutdown writes an "interrupted" summary turn |
| AG-010 | Controls, audit view and agent indicators are hosted in the Agents tool window (AW-009); the always-visible indicator stays reserved status chrome |
| EM-011 | Adds the `sorite.ai` record (ADR 0082), the AI-off migration, provider dependencies and disabled-is-dead tests for the conversation store and views |
| NF-022 | Note only: descriptors for tab types arrive with ADR 0080 in Phase 4; no scope change |
| P4-010 | Restores editor groups and contributed tabs lazily with restore tokens (ADR 0080 decision 3) |
| P4-033, P4-034 | Context, tools and workflows are invoked from conversations; answers render with the provenance taxonomy (spec section 9) |
| P4-035 | Manifest `[[contributes.views]]` and tab type descriptors use the ADR 0080 shapes |
| P4-040, P4-041 | Reliability and security reviews include conversations, the store and concurrent runs |
| P4H-007, 009, 010, 017 | Agentic workloads: long conversations, streaming, two concurrent runs, restore of 20 conversation tabs |
| P5-005 | Optional layout presets (traditional, conversation-first, hybrid) that only rearrange views |
| P5-016, P5-017, P5-018 | Conversation progress and errors, keyboard and screen-reader paths, UI performance verification |

## 7. Risks

| Risk | Mitigation |
|---|---|
| Confusing "Sessions" (conversations) with ADR 0076 "agent sessions" | Interface terms of spec section 3; D2 |
| Conversation persistence stores sensitive text | Private per-user storage, retention, delete and export controls; one-click off switch (D5) |
| Concurrent runs conflict or exhaust resources | Limits, one state-changing run per root, stale proposals, aggregate budgets |
| Generic mechanisms grow into a UI framework | ADR 0080 limited to four mechanisms, each with a non-AI consumer test; no layout engine |
| NF-020 rework | Its components, transcript and confirmations are reused; only its container changes (D3) |
| Packaging before EM-008 | Contributions registered by the AI host until EM-011; ids stable |
| Long conversations hurt memory and latency | Paged store, virtualised transcript, bounds; AW-013 measures |

## 8. Owner decisions

| # | Decision | Recommendation |
|---|---|---|
| D1 | Placement | Option A (section 4); no Phase 3 change |
| D2 | Name of the left window | "Sessions" as requested, items called conversations, ADR 0076 records shown as authorisations; alternative: title it "Conversations" |
| D3 | NF-020's AI Assistant view | Replace at AW-009: chat moves to conversation tabs, agent tab becomes the Agents window; reuse all NF-020 components |
| D4 | Accept ADRs 0080, 0081, 0082 | Accept in principle now; formal acceptance at AW-010 |
| D5 | Conversation persistence default | Persist by default in private local storage with retention of 90 days after last activity for archived conversations and a one-click off switch; this changes today's opt-in default, so it needs your explicit yes. Alternative: keep opt-in |
| D6 | Concurrency defaults | 2 live agent runs per workspace, 4 in total, 1 delegated child per run, one state-changing run per root |
| D7 | Worktree isolation for agents | Evaluate in AW-012 only; implementation needs a separate approval |
| D8 | Delegated tasks and multi-agent orchestration | Child runs only on the person's request or a plan step needing isolation; no automatic multi-agent planner in Phase 4 |
| D9 | Existing tab kinds (artifact, comparison, history) | Migrate to contributed types only when their package is next touched |
| D10 | Code location of Sorite AI | Stay compiled in under `crates/` (ADR 0082); revisit after P4-035 |
| D11 | Layout presets | Optional, Phase 5 (P5-005) |

## 9. What this plan does not do

No implementation, no change to the access rule or to ADR 0076/0077 gates, no change to 036, NF-020, NF-022 or any running queue, no executable extension runtime, no external agent protocol, no remote targets, no change to ADR 0044 or to the frozen WebView workbench.

## Owner decision (2026-12-12)

The owner approved the plan **as recommended** (decision card, 2026-12-12 04:10 UTC):

| # | Decision |
|---|---|
| D1 | Placement option A: Phase 4, interleaved with the AG queue (section 4); no change to Phase 3, 036, NF-020 or NF-022 |
| D2 | The left window is titled **Sessions**; its items are conversations; ADR 0076 records are shown as authorisations |
| D3 | NF-020's AI Assistant view is replaced at AW-009: chat moves to conversation tabs, the agent tab becomes the Agents window; NF-020 components are reused |
| D4 | ADRs 0080, 0081 and 0082 accepted in principle; formally accepted at AW-010 (2026-12-19) |
| D5 | **Conversations are persisted by default** in private local per-user storage, with a one-click off switch, per-conversation delete and export, and retention of archived conversations for 90 days after their last activity. This replaces today's opt-in `[ai] keep_history` default for the new conversation store (AW-005); the setting remains the off switch |
| D6 | 2 live agent runs per workspace, 4 in total, 1 delegated child per run, one state-changing run per root |
| D7 | Worktree isolation evaluated in AW-012 and deferred (owner, 2026-12-24); scoped writer ownership and a complete revision vector built instead. Worktrees need a separate approval |
| D8 | Delegated child runs only on the person's request or a plan step needing isolation; no automatic multi-agent planner in Phase 4 |
| D9 | Existing tab kinds migrate to contributed types only when their package is next touched |
| D10 | Sorite AI code stays compiled in under `crates/`; revisited at P4-035 |
| D11 | Layout presets optional, in Phase 5 (P5-005) |

Recorded in ADRs 0080 to 0082, the specification, the queue README and the amended packages of section 6 (AG-003, AG-005, AG-010, EM-011, NF-022 note, P4-010, P4-033, P4-034, P4-035, P4-040, P4-041, P4H-007, P4H-009, P4H-010, P4H-017, P5-005, P5-016, P5-017, P5-018), and in the Phase 4 order.


## Amendment 2026-12-25: agent, skill and capability management

Owner-requested [P4-035A management views](../architecture/platform/agent-skill-capability-management.md) run after P4-035 and before AW-013/014. They reuse the existing Agents/Sessions windows, registry and shared UI. AW-013 validates matched overhead and disable/close lifecycle; AW-014 traces scope and limitations. No second agent lifecycle or production MCP/runtime decision.
