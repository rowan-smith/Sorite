---
title: Agentic workbench validation
sidebar_label: Agentic workbench validation
---

# Agentic workbench validation

:::info[In progress]

Evidence for the [unified agentic workbench queue](./agentic-workbench.md) (`/next-impl/agentic-workbench/`, AW-001 to AW-014), which runs in Phase 4 beside the [agentic operation queue](./agentic-operation-validation.md). Performance figures are advisory and never a gate (AGENTS.md). AW-004 to AW-009 wait for the owner's acceptance at AG-006.

:::

## Status

| Package | Title | Status |
|---|---|---|
| AW-001 | Reconcile the baseline | Done ([below](#aw-001)) |
| AW-002 | Workspace tab type contract and contributed tabs | Next (Stage A, alongside AG Stage A) |
| AW-003 | Subject contexts, view badges and structured progress | Not started |
| AW-004 to AW-009 | Conversations, runs and views | Wait for AG-006 acceptance |
| AW-010 | Checkpoint A (STOP) | Before P4-033 |
| AW-011 to AW-014 | Integration, evaluation, performance, final checkpoint | After the P4-034 checkpoint and AG-019 |

## AW-001: Reconcile the baseline {#aw-001}

Read on `claude/project-thread-d20nhx` at `aa3c4b68` (AG-001) on 2026-12-18. The plan's audit ([section 2](./agentic-workbench.md#2-audit-of-the-current-implementation)) was written on 2026-12-12 against `2eb75cf` and the native frontend branch at `2c970ba`, with NF-020 still in progress. No production code changed.

### What the dependencies delivered

| Dependency | State | Evidence |
|---|---|---|
| NF-020 (native AI views) | Done: right-bar AI view with Chat and Agent tabs, bounds `MAX_TURNS` 200 and `MAX_ACTIVITY` 300 | `crates/ide-workbench/src/model/ai.rs`, `apps/desktop/src/ai_ui.rs` |
| NF-022 (registry-driven views) | Done, as an adapter: built-in views stay in the static `VIEWS` table; declarative views from the presentation registry are added per window through `views::set_contributed` and merged by `all_views()` | `crates/ide-workbench/src/model/views.rs` |
| Phase 3 036 (AI completion) | Done and accepted: model picker, credential store (ADR 0091), AI isolation (ADR 0092), 15 registry tools | [Agentic operation validation, AG-001](./agentic-operation-validation.md#ag-001) |
| P4-001 | Done | [Phase 4 validation](./phase-4-validation.md#p4-001) |
| AG Stage A | AG-001 done (`aa3c4b68`); AG-002 to AG-005 not started; **AG-006 not reached, so not accepted**. The AI debugger-control exclusion stands | [Agentic operation validation](./agentic-operation-validation.md#status) |

### Plan section 2, re-checked

| Area | Plan (2026-12-12) | Now | Difference |
|---|---|---|---|
| AI session | One `AiSession` per window: `Chat`, `Agent { run }`, shared `Runs` state machine | Same (`ai_session.rs`: `chat`, `inline`, `agent`, `workflows`, `agents`, runs) | None |
| History | One private file, only with `[ai] keep_history` (default off) | Same (`config.rs`, `keep_history: false`) | None |
| Agent | `AgentRun`: objective, `AgentLimits`, plan and task approvals, one in-flight tool call | Same (`ide-ai/src/agent.rs`) | None |
| Native AI view | NF-020 in progress | Done (above) | Finished |
| Agent authority | ADRs 0076 and 0077 in principle; exclusion in `caller_rule` | Same; AG-001 found the debugger's methods skip the access check entirely, so the exclusion holds because nothing exposes them to agents | Recorded in [AG-001](./agentic-operation-validation.md#ag-001-section-3); no AW change |
| Model providers | Provider kinds registered unconditionally; bundled extensions at EM-011 | Same | None |
| Views and docks | `ViewDescriptor` with `BuiltIn`, `Declarative`, `Isolated` refused | Same (`presentation.rs`) | None |
| Native view placement | Static `VIEWS` table until NF-022 reads the registry | Static table plus contributed declarative views (NF-022) | AW-002 amended |
| Editor-area tabs | `TabKey`: `Document`, `Artifact`, `Comparison`, `History` | Adds `Preview` (NF-021) and `Documentation` (Phase 3 034); `Groups<K>` unchanged | AW-002 amended |
| Restoration | Docks and options restored; editor groups and tabs not | Same: `WorkbenchLayout` holds docks, order, bar, options, zen | P4-010 still owns it |
| Commands | Core registry, six contexts, menus over command ids | Same | None |
| Manifests | `[[contributes.views]]` not accepted; `ui.customView` reserved | Same: `Contributes` has themes, languages, decorations, commands, settings, capabilities, adapters, keymaps, setting groups | None |
| Status bar | Reserved `sorite.status.trust`, `.sharing`, `.ai_approval`, `.attribution` | Same | None |
| Notifications and progress | `NotificationProgress { fraction, cancellable }`; no step lists or view badges | Same; a badge colour token exists (`tokens.rs`) but no view-badge mechanism | None (AW-003) |
| Proposals | One lifecycle, person approves | Same | None |
| Worktrees | Git provider lists worktrees; no provider-neutral isolated copy | Same | None (AW-012) |

Every remaining AW package names real types and dependencies; only AW-002 needed an amendment.

### Checks

| Command | Result |
|---|---|
| Docs build (`npm run build` in `docs/`) | Success, no broken links or anchors |

No code changed, so no crate tests were selected.

### Limits

- Read from the code; nothing was exercised. The baseline measurements (memory, threads, typing with AI off and on) are AG-001's and are not repeated here.
