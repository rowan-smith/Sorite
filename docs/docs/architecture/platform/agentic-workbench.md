---
title: Unified agentic workbench
sidebar_label: Agentic workbench
---

# Unified agentic workbench

:::info[Status: implemented]

Requested by the owner on 2026-12-12 ("Proposal: Unified Agentic Workbench") and approved the same day as recommended ([owner decision](../../roadmap/agentic-workbench.md#owner-decision-2026-12-12)); ADRs 0080 to 0082 were accepted at AW-010 on 2026-12-19. It is built, except for delegated child runs ([final checkpoint](../../roadmap/agentic-workbench-validation.md#aw-014)). Decided with [ADR 0080](../../adr/0080-workbench-tab-types-and-generic-surface-contributions.md) (generic workbench contributions), [ADR 0081](../../adr/0081-conversations-agent-runs-and-execution-authority.md) (conversations, agent runs and execution authority) and [ADR 0082](../../adr/0082-sorite-ai-bundled-extension.md) (Sorite AI as a bundled extension). Plan, audit, placement and owner decisions: [Agentic workbench plan](../../roadmap/agentic-workbench.md). Security and performance: [assessment](../../roadmap/agentic-workbench-assessment.md). Queue: `/next-impl/agentic-workbench/` (AW-001 to AW-014).

This specification **builds on** the approved [agentic operation](./agentic-operation.md) architecture (ADRs 0076 and 0077, AG-001 to AG-019) and does not replace or weaken any part of it. Agentic debugging has been available in normal sessions on Linux and Windows since AG-012 (2026-12-22).

:::

## 1. Purpose

Make AI-assisted work a first-class workspace capability of the native workbench without separate application modes:

- a **Sessions** tool window (left bar) that lists persistent conversations;
- **conversation tabs** in the editor workspace, beside source files, diffs and other tabs;
- an **Agents** tool window (right bar) that shows what agents are doing, what they own and what waits for the person.

Three ways of working, traditional, conversation-first and hybrid, are arrangements of the same workbench, never modes. Turning AI off leaves a complete traditional IDE with no AI-specific activity.

## 2. Principles

1. **No AI-specific infrastructure.** Docking, tabs, layout, restoration, commands, context actions, settings, status items, notifications and progress use generic contribution mechanisms that any first-party or future third-party extension can use (ADR 0080). AI is their first large consumer, not their owner.
2. **One agent architecture.** Agent runs (`ide_ai::run`), agent sessions and charters (ADR 0076), ownership, budgets, generations, audit and cleanup are those of the approved agentic operation plan. This proposal adds a persistent *conversation* record and views; it adds no second agent subsystem.
3. **Persistence never carries authority.** A conversation is history. Authority exists only in a live agent session under an approved charter, which ends with its run and never resumes (ADR 0081).
4. **Services own lifecycles, views only show them.** Closing a conversation tab, hiding the Agents window or restoring a layout never starts, stops or changes execution.
5. **Reuse authoritative state.** Conversations and agents read the same subsystems the person uses (index, project model, diagnostics, VCS, tests, debugger, profiler, Services). No AI-specific copy of IDE state, no parallel implementation of an IDE service.
6. **Honest provenance.** Every statement shown is labelled observed, authoritative, derived or hypothesis (section 9).
7. **Lazy and bounded.** Nothing AI-specific exists until it is used; every list, history, stream and cache has a bound and an overload behaviour.

## 3. Entities and terms

The words below are used with exactly these meanings in this specification, the ADRs and the queue.

| Entity | What it is | Owner (service) | Persistent? | Grants authority? |
|---|---|---|---|---|
| **Conversation** | A titled, persistent record of turns between the person and models, with references, attachments by reference, model choice and links to the agent runs it started | Conversation store, part of the AI host in the core (ADR 0081) | Yes, in private per-user storage | **No** |
| **Turn** | One message of a conversation: the person's prompt, a model answer, a structured plan, a run summary or a system note | Conversation store | Yes (bounded) | No |
| **Agent run** | One model-driven loop with an objective and model-side limits (`ide_ai::run`, `AgentRun` today), started from a conversation turn | AI host (`ide_core::ai_session`, generalised to a bounded set of runs) | No; its summary is written to the conversation when it ends | No by itself |
| **Agent session** (ADR 0076) | The charter-bound authority attached to exactly one agent run: scope, classes, budgets, generation, owned-resource ledger, audit | Agent session subsystem (AG-003) | Only its sealed audit record (AG-003) | **Yes, while Active and only within the charter** |
| **Delegated task** | A child agent run started by a run, under the parent's charter and budgets | AI host | No | Only through the parent's agent session |
| **Workspace resource** | Documents, proposals, debug sessions, breakpoints, tasks, test runs, processes, captures, files | Their existing subsystems, with ownership tags (AG-002) | As today | n/a |
| **View** | Sessions tool window, conversation tab, Agents tool window | `ide-workbench` read models, drawn by `apps/desktop` | Layout only | Never |

**Naming in the interface.** The owner's brief calls the left tool window "Sessions". Inside Sorite "agent session" already names the ADR 0076 authority record. To keep both clear, the interface shows the left window as **Sessions** and its items as **conversations**, and shows ADR 0076 records as **authorisations** ("Authorised for 30 minutes: tests, debugging"). The owner confirmed the title "Sessions" (decision D2).

## 4. Lifecycle models

### 4.1 Conversation

```mermaid
stateDiagram-v2
  [*] --> Draft: New conversation (nothing stored until first send)
  Draft --> Open: first turn sent
  Draft --> [*]: closed unsent
  Open --> Open: turns appended, renamed, model changed
  Open --> Archived: person archives
  Archived --> Open: person reopens
  Open --> Deleted: person deletes
  Archived --> Deleted: person deletes or retention expires
  Deleted --> [*]
```

- **Indicators are derived, not stored.** A conversation's indicator comes from its runs: *active* (a run is Planning, Working, RunningTool or waiting), *needs approval* (a run or its agent session waits for the person), *interrupted* (the last run was interrupted, revoked or lost at shutdown), *failed* (the last run failed), *completed* (otherwise). After a restart every run that was live is shown as *interrupted*; none is resumed.
- **Association.** A conversation records the workspace it was created in (the workspace identity the layout store already uses) and, as metadata observed when each run started, the roots, VCS provider, branch or revision and worktree. This is context for the person and for filtering; it is never used to authorise anything.
- **Model choice.** A conversation remembers the provider and model chosen for it (036's picker). Sharing grants stay bound to provider, model and endpoint (ADR 0056); a changed endpoint asks again.
- **Search.** Titles and, when the person searches, turn text are searched in the private store with the shared bounded search primitives. Conversation text is never included in workspace search, diagnostics, logs or crash reports.

### 4.2 Agent run inside a conversation

```mermaid
stateDiagram-v2
  [*] --> Planning: person sends an objective (or asks the conversation to act)
  Planning --> PlanReady
  PlanReady --> Working: person approves the plan (existing flow)
  PlanReady --> Ended: person declines
  Working --> NeedsCharter: run asks for authority (ADR 0076 charter request)
  NeedsCharter --> Working: charter approved: agent session Active
  NeedsCharter --> Working: charter declined: run continues read-only, or ends
  Working --> Ended: done, failed, cancelled, budget, revoked, AI disabled, shutdown
  Ended --> [*]: summary turn written to the conversation, agent session Draining then Closed
```

- The AI host owns the run; the agent session subsystem owns the charter (ADR 0076 section 4.3). The run state machine is today's (`AgentState`), keyed by `RunId` instead of being the single `Agent.run`.
- **Resume means a new run.** "Continue" in a conversation starts a new agent run whose model context includes the conversation's history (bounded, previewed and shared under the existing grants). Any authority needs a new charter. A charter is never copied, reused or re-approved silently (ADR 0076 D10).
- **No implicit termination by views.** Closing the conversation tab, the Sessions window or the Agents window leaves the run as it is. The run ends only by its own outcome, the person's explicit action (Stop, Revoke, End, Take over), a revocation trigger of ADR 0076, AI being disabled, or shutdown.
- **Shutdown.** Runs are cancelled and agent sessions drained with AG-005 cleanup before exit (bounded); the conversation keeps a summary turn "Interrupted by shutdown".

### 4.3 Concurrency

- The AI host holds a bounded set of runs. Defaults (decision D6): at most **2 live agent runs per workspace and 4 across all windows**, plus at most 1 delegated child per run. Chat answers (no tools) are not agent runs and are bounded by the existing scheduler.
- **Scoped writer ownership (AW-012).** A state-changing run owns folders: every open folder by default, or its approved charter's roots (`ide_core::agent_ownership`). Ownership is taken atomically when the run starts. A second writer is admitted only if no folder of either run nests the other or aliases it through a link, the two are not in one repository (same common storage, so worktrees of one repository conflict), and no project spans both. While the project model is not ready, or a project's facts carry unresolved notes, Sorite cannot prove independence and refuses. Only the person widens a run's folders, through charter approval. Ownership ends with the run, on cancellation, failure or permission change. Proposals and tasks outside the owned folders are refused. Several read-only runs may work beside a writer.
- ADR 0076's aggregate budgets and D4 (one live agent-owned debug session globally) are unchanged and apply across all runs.
- **Ordinary work uses one run.** Delegation is not used unless the person asks for it or the plan step needs isolation; Phase 4 delivers no automatic multi-agent planner (decision D8).

### 4.4 Changes made by agents and by the person

- Agents never write files: every change is a proposal (ADR 0058, `ide_core::proposals`). Proposals already carry base revisions and file versions and are checked on submission and again at approval. A proposal whose base moved because the person or another run changed the file is shown as **stale**, never silently rebased or force-applied; the person can ask the run to regenerate it.
- **Workspace revision tracking (AW-012).** Each run keeps a bounded revision vector (`ide_core::agent_revisions`): per-root and permission epochs; each file it read with the editor revision, unsaved state and disk version; the head and path status of each repository involved (VCS contract 1.2 `StatusReport::head`); the project-model generation; and the revisions behind the diagnostics, test results, debugger and project evidence it used. It is fed by the existing document events, file watcher and VCS status, with no polling and no file reads. The Agents window names what went stale. A state-changing step (a task) is refused while files, repositories, folders or the project changed; out-of-date evidence alone is shown, not refused, so the run can refresh it. Bounds: 256 files, 16 repositories, 64 evidence items. Beyond them, or after a watcher rescan, the vector reports "may be out of date". Nothing is recomputed, rebased or overwritten automatically.
- **Isolated changes and worktrees.** A run may be scoped to a separate worktree only when the VCS provider offers an isolated working copy capability (Git worktrees today), the worktree is added as a workspace root with its own trust, and the charter names that root. Evaluated in AW-012 and **deferred** by the owner (2026-12-24): the provider-neutral isolated-copy design stays a proposal, worktrees are not a sandbox, and implementation needs a separate approval after an evaluation of disk, build caches, language-server memory, startup and cleanup, trust, recovery and reviewed transfer of changes. Runs act through proposals in the person's working copy.

## 5. Views

All three views are `ide-workbench` read models drawn by `apps/desktop`, registered through the generic contribution mechanisms of section 6, built lazily, and doing no work while hidden (their counters prove it, as for every NF view).

### 5.1 Sessions tool window (left bar)

- List of conversations of the current workspace (filter "all workspaces"), newest activity first, virtualised, with title, indicator, last activity, associated branch or worktree, and pending-approval badge.
- Create, rename, search, archive, reopen, delete (with confirmation), export (Markdown or JSON, values redacted as in the audit export).
- Opening an item opens or focuses its conversation tab; it never starts a run.
- The view's badge (ADR 0080) counts conversations needing approval; the badge is driven by core state, not by polling.
- Coexists with Project, Search, Git and others under the normal left-bar rules (U4, U6); it can be moved to any dock.

### 5.2 Conversation tab

- A contributed workspace tab type (`sorite.ai.conversation`, ADR 0080) that splits, moves, pins, maximises, closes and restores like any tab. Several conversations can be open in different groups; a conversation is open in at most one tab per window.
- **Transcript.** A virtualised, read-only document laid out by the editor view (as NF-020's `Transcript` already does), so text is shaped, selectable and accessible. Only visible turns are laid out; older turns are paged from the store on demand.
- **Prompt.** Multiline editor (the editor view in a single-document mode) with send, stop, attach and reference insertion (`@file`, `#symbol`, diagnostics, tests, changes, selection), each reference resolved by the core to a typed record before it is shown or shared.
- **Model and provider picker** per conversation (036's picker, registry-driven).
- **Streaming.** Answers stream from the AI host's job events, coalesced to at most one layout update per frame; partial text is appended, never re-laid out whole.
- **Structured plans, progress and results.** A plan is a checklist rendered from the run's plan record; progress uses the generic structured progress record (ADR 0080); results summarise changed files, proposals, test outcomes and evidence with links.
- **Permission requests** appear in the transcript only as a status line ("Waiting for your approval") with a button that opens the reserved first-party approval chrome (charter dialog, send preview, task approval). The transcript, which shows model-controlled text, never contains an approve control.
- **Interactive references.** Files, symbols, diagnostics, tests, VCS changes, proposals and evidence records are links resolved through the core; opening one navigates the workbench (editor, diff, Problems, Tests, debugger) without moving keyboard focus unless the person clicked it.
- Closing the tab asks nothing and stops nothing. If a run is live the tab title shows it, and the Agents window still lists it.

### 5.3 Agents tool window (right bar)

- Active and recent agent runs (bounded list, newest 50 per workspace in memory; older ones only as conversation summaries).
- For each: state, objective, conversation link, plan step, current operation, affected resources (roots, configurations, debug sessions, processes, test runs), modified files and pending proposals, pending approvals, budget use against the charter (time, operations, state-changing operations, owned resources, output bytes; process-tree CPU and memory where the supervisor measures it, otherwise "unavailable", never estimated, ADR 0072 decision 4).
- Controls: Stop (run), Interrupt, Resume, Take over, Revoke, End (agent session; AG-005 semantics). These are the AG-010 controls hosted in this window; the always-visible agent session indicator of AG-010 stays in fixed chrome (status bar reserved item), so hiding the window never hides the controls.
- Execution history and audit: the AG-010 audit view opens from a run; metadata is labelled distinct from runtime evidence.
- Filter: "This conversation" (follows the focused conversation tab) or "All in workspace".
- Hiding the window stops its sampling and rendering, never a run.

### 5.4 The NF-020 AI Assistant window

NF-020 (in progress on the native frontend branch) builds the native AI Assistant right tool window with Chat and Agent tabs over today's single chat and single agent run. It stays as built. At AW-009 (decision D3, approved):

- the Chat tab is replaced by conversation tabs (an "Ask" command opens or focuses the most recent conversation tab, or a new one);
- the Agent tab becomes the Agents tool window, which takes over the right-bar slot and the `ai` view id is retired with a layout migration;
- inline suggestions, previews and every first-party confirmation built in NF-020 are reused unchanged.

Implemented at AW-009: **AI > Chat** opens the chat's conversation (or a new one) in the tab's **Chat** mode, and a conversation tab switches between Agent and Chat modes. A chat question and its answer are turns of the conversation, and the conversation's recent questions and answers are the chat's history. Contextual AI commands start a new conversation each. With AI off or not set up, **AI > Chat** shows a setup dialog instead (the tabs exist only while AI is on). The `ai` view id is retired: a stored layout naming it names `sorite.ai.agents`, and the native default right view is Notifications. The WebView workbench keeps its own AI view.

### 5.5 Workflows as arrangements

| Workflow | Arrangement of the same workbench |
|---|---|
| Traditional | Editors central; Agents window on the right when wanted; conversations in a side group or not open |
| Conversation-first | A conversation tab maximised (editor-area maximise); Sessions on the left; Agents on the right |
| Hybrid | Conversation, source, diff, debugger, tests and Agents arranged in groups and docks |

Switching is ordinary layout change. Optional **layout presets** that rearrange existing views are considered in Phase 5 (P5-005); a preset never changes behaviour, enablement or authority.

## 6. Shared contribution mechanisms (ADR 0080)

Audit of today's contracts and what the proposal needs. "Exists" means in the core or `ide-workbench` on the branches of 2026-12-12; detail and file references are in the [plan's audit](../../roadmap/agentic-workbench.md#2-audit-of-the-current-implementation).

| Mechanism | Today | Needed | Proposal |
|---|---|---|---|
| Left and right tool windows | Core presentation registry: `ViewDescriptor` with `default_dock` left, right or bottom, built-in or declarative content, `when` conditions, origin; native shell uses a static `VIEWS` table until NF-022 reads the registry | Contributions registered and removed with extension activation; built-in renderers chosen by id | Use as is. NF-022 already moves the native shell onto the registry. Registration and removal follow the extension lifecycle (EM-008). |
| Bottom dock | Same registry, `Dock::Bottom` | Same | Use as is |
| View badges and attention | None | Pending approvals, counts | **New, generic:** `ViewBadge { count, level }` supplied by a registered capability query, pushed by invalidation; reserved levels cannot imitate trust or approval chrome |
| Non-file workspace tab types | None. `TabKey` is a closed enum (`Document`, `Artifact`, `Comparison`, `History`) | Conversation tabs; also useful for database consoles, HTTP requests, Services logs, profiler captures | **New, generic:** tab type descriptors and `TabKey::Contributed { type, instance }`; section 6.1 |
| Layout and tab restoration | `WorkbenchLayout` stores docks, order, bars, options; editor groups and tabs are not restored; P4-010 owns session restore | Restore conversation tabs lazily | **New, generic:** restoration tokens per tab type, restored as inert placeholders until shown; delivered with P4-010 (amendment) |
| Commands | Core command registry; contexts `Workspace`, `Trusted`, `Editor`, `Selection`, `ExplorerFile`, `ExplorerFolder`; agent operation descriptors from AG-004 | Context actions on symbols, diagnostics, tests, changes, debug frames, conversation references | **New, generic:** typed subject contexts (`Symbol`, `Diagnostic`, `Test`, `Change`, `StackFrame`, `Reference`), each carrying a core-resolved subject id, plus named menu locations |
| Settings | ADR 0074 declarative extension settings, settings sections in the registry | AI settings pages | Use as is |
| Status bar | `StatusItemDescriptor`, reserved ids including `sorite.status.ai_approval` | Agent indicator | Use as is; the AG-010 indicator is reserved chrome |
| Notifications and progress | Core notifications with `NotificationProgress` (fraction, cancellable); notification centre (UI-006) | Structured plan progress | **New, generic:** optional bounded step list on a progress record (`steps ≤ 32`, each pending, running, done, failed, skipped), usable by tasks, builds, indexing and agents |

### 6.1 Workspace tab types

- **Descriptor** (data, registered like a view): `id`, `title`, `icon`, `content` (`BuiltIn` now; `Declarative` later with P4-035), `instance` key rules (opaque, at most 128 bytes, validated by the owning service), `restore` (`Lazy` or `Never`), `singleton` (one instance per window), `origin`.
- **Instances** are owned by a service, not by the tab. The tab holds `(type, instance)`; its title, dirty state and icon come from the owning service through a registered capability query. Opening an instance whose owner refuses (deleted conversation, disabled extension) shows a placeholder with the reason.
- **Close semantics.** Closing a contributed tab only closes the view. A tab type may declare `confirm_close` with a reason supplied by its service (for example unsent prompt text); it can never cancel work on close.
- **Workbench operations** (split, move, pin, maximise, reopen closed, drag between groups) are generic over `TabKey` and need no per-type code. Existing variants (`Artifact`, `Comparison`, `History`) may migrate to contributed types later; migrating them is not required (decision D9).
- **Isolation.** A contributed tab is drawn by first-party renderers selected by type id, or (later) declaratively. Extension-drawn surfaces remain refused until an enforceable boundary exists (`ViewContent::Isolated`, ADR 0055).

### 6.2 Restoration

- Workspace state (P4-010) stores groups and tabs with, for contributed types, `(type, instance, restore token ≤ 512 bytes)`.
- On start the shell creates placeholders only. Nothing is activated, loaded or contacted until a placeholder is shown; then the owning service resolves it. A conversation tab therefore loads only its title at start and its visible turns when shown; it never contacts a model provider, starts a run or creates an agent session.
- If the contributing extension is disabled, placeholders stay with "Unavailable: Sorite AI is turned off" and can be closed; they are dropped after a bounded number (16) per window.

## 7. Extension boundary (ADR 0082)

### 7.1 Sorite AI as a bundled extension

`sorite.ai` (category `ai`) is a bundled first-party extension in the one registry (ADR 0071). Its manifest declares:

- views `sorite.ai.sessions` (default left) and `sorite.ai.agents` (default right);
- the tab type `sorite.ai.conversation`;
- AI commands and context actions (Ask about symbol, Explain diagnostic, Add to conversation, Open in conversation, ...), using subject contexts;
- settings (ADR 0074): conversation persistence and retention, concurrency limits within the core's hard bounds, default model routing;
- the status item for agent activity count (the safety indicator is reserved core chrome and is **not** contributed);
- a dependency relationship with the model provider extensions (below).

### 7.2 What stays outside the extension

| Stays in the core or shared crates (authoritative) | Why |
|---|---|
| Workbench docking, tabs, layout, restoration, menus, notifications, progress | Generic (ADR 0080) |
| Access check, caller identity, charters, agent session subsystem, generations, budgets, audit, cleanup | Security (ADRs 0053, 0076) |
| Proposals and reviewed edits, workspace ownership and trust, sharing grants, credential store | Shared platform services |
| Process supervision, resource attribution, deactivation contract | ADRs 0072, 0054 |
| Approval chrome (charter dialog, send preview, task approval, agent indicator) | Reserved first-party chrome (presentation `RESERVED_IDS`) |

### 7.3 Where the code lives

ADR 0078's boundary forbids extension crates under `/extensions` from depending on `ide-ai` or `ide-core`. Moving the agent engine or the conversation store into an extension crate would need new public contracts for runs, tools, context sources and the store. The proposal therefore keeps the AI engine in `ide-ai` and the AI host and conversation store in the core, compiled in, and makes them **reachable only while `sorite.ai` is enabled and active** (ADR 0071 decision 3). The views' read models stay in `ide-workbench` and their renderers in `apps/desktop`, registered only while the extension is active. A later move of code into `/extensions/ai/` is possible once contracts mature (P4-035) and is not part of this proposal. No executable extension runtime is introduced (P4-036 stays the only place that question is decided).

### 7.4 Model providers

Each model provider kind stays its own bundled extension binding `sorite.ai.models` (EM-011), independently enabled and disabled. Providers declare `sorite.ai` as a dependency: disabling `sorite.ai` lists them in the disable plan; disabling one provider leaves the others and the workbench views working, and conversations that used it show "provider unavailable" for new turns. Credentials stay in the credential store across disable (EM-011).

### 7.5 Disabling AI

Disabling `sorite.ai` (or the existing AI off setting, which becomes the same switch at EM-011) follows the ADR 0072 disable plan: running agent runs are listed; on confirmation runs are cancelled and agent sessions drained by AG-005 cleanup; views, tab type, commands, status item and settings pages are unregistered; open conversation tabs become placeholders; the conversation store is closed and its files kept. Afterwards no AI thread, timer, registry entry, cache or process exists, and start-up does no AI work (the AI-disabled guarantee of ADR 0076, measured in AW-013).

## 8. Integrated engineering capabilities

Conversations and agents consume existing capabilities only through the registries of PF-009 and PF-015 and the agent operation classes of ADR 0076. Each row names the source package; nothing is reimplemented.

| Capability | Source | In conversations | In agent runs |
|---|---|---|---|
| Semantic analysis, workspace index, symbols, references | P4-002 to P4-006, P4-011, P4-033 | `#symbol` references, answers citing index facts | Query classes via P4-033 tools |
| Project and dependency graphs | P4-007, Phase 3 028, P4-031 | Graph references open the graph view | Read classes |
| Refactoring and previews | P4-013, P4-014 | Refactor results shown as proposals | Proposals only |
| Diagnostics and inspections | P4-016, P4-017 | Diagnostic references, explain | Read classes |
| Git, diffs, reviewed changes | Phase 3 006 to 010, 037; AG-015 | Change references open diffs | VCS proposals (AG-015) |
| Build and tasks | Phase 3 018; ADR 0063 | Task outcomes as observed results | Charter-scoped configurations |
| Testing and coverage | Phase 3 026, 027; P4-024; AG-013 | Test references open the Tests view | AG-013 |
| Profiling | Phase 3 031 to 033; P4-025; AG-014 | Capture references | AG-014 (own launches) |
| Debugging, prediction | Phase 3 019, 020; P4-026, P4-027; AG-007 to AG-012 | Evidence records | Only after AG-006 and AG-012 |
| Database, Docker Services | P4-028/029 (gated); DS; AG-016, AG-018 | Where approved | Where approved |

## 9. Provenance of what is shown

One display taxonomy, mapped onto existing records (no new evidence store):

| Shown as | Meaning | Existing source |
|---|---|---|
| **Observed** | Something Sorite ran or read: task, test or debugger output, VCS state, file text | ADR 0076 evidence `observed`; tool results |
| **Authoritative** | A semantic fact a provider marks authoritative | P4-002 semantic fact model (authoritative) |
| **Derived** | Computed by Sorite, not directly observed: approximate facts, impact analysis, predictions | P4-002 approximate facts; ADR 0076 evidence `predicted` |
| **Hypothesis** | Model-generated claim; cites the evidence ids it relies on | ADR 0076 evidence `hypothesis` |

Each is drawn with a label and an icon, never by colour alone, and a hypothesis without resolvable citations is marked "uncited".

Implemented in AW-011 as `ide_core::ai_references::Provenance` (icons: eye, shield, layers, sparkle). Answers reference results as backticked `evidence:N`, `test-run:N`, `profile:N`, `change:path` and `view:architecture|inspections|refactoring`. The core resolves them (`Ide::ai_answer_references`) to what exists, evidence only within the conversation's own agent sessions and never when two of them share the number, at most 16 per answer. Each opens its authoritative view. Services and databases have no references until they are approved.

## 10. Performance and resource requirements

| Area | Requirement |
|---|---|
| AI disabled | Zero AI threads, timers, registry entries, caches and processes; no start-up work; idle memory, CPU and typing latency equal within measurement noise to a build without AI (AW-013, ADR 0076 section 10) |
| Lazy activation | `sorite.ai` activates on first use of an AI command, view or tab; restoring a layout with AI views or conversation tabs creates placeholders only |
| Long conversations | Turns stored in append-only chunks on disk; in memory only the visible window plus a bounded cache (default 256 turns or 4 MiB per open conversation, 16 MiB across all); a 10 000-turn conversation opens in under 200 ms advisory and costs no more memory than a 300-turn one |
| Rendering | Virtualised: only visible turns are laid out; layout is cached per turn and invalidated by width or theme |
| Streaming | Job events coalesced to one model update per frame; append-only layout of the streaming turn; bounded event queue per run with drop-to-latest for progress and back-pressure for text |
| Event histories | Agent activity, audit (ADR 0076 limits), Agents list (50 runs), notifications (UI-006 bounds), each with a stated bound |
| Concurrent agents | Defaults of section 4.3; aggregate CPU and memory of agent-owned process trees reported from the supervisor; owner-thread work per agent call within B-2 (10 % / 1 ms) |
| Responsiveness | No AI work on the UI thread or the owner thread beyond bounded bookkeeping (F-2); typing p95 unchanged with two runs active |
| Cancellation | Stop takes effect on the owner thread before the next agent operation (ADR 0076); resource cleanup measured |
| Restoration | 20 restored conversation tabs add no network, no provider activation and less than 2 MiB before they are shown |
| No polling | Views refresh on invalidations (`ai`, `agentSession`, `presentation`), never on timers; sampling of process resources only while the Agents window is shown, at most once a second (ADR 0072 decision 5) |

Benchmarks and regression tests cover the whole process tree (PF-016 harness, Phase 4H methodology); numbers are advisory and recorded with conditions, never a CI gate (AGENTS.md).

## 11. Security requirements (summary)

Full assessment: [Agentic workbench assessment](../../roadmap/agentic-workbench-assessment.md).

- Conversation persistence grants nothing; resumed conversations need new charters; restored tabs cannot start runs.
- Approvals only in reserved first-party chrome, never in the transcript; model text cannot create a control.
- References are resolved by the core to typed records; paths from model text become links only for files in the core's file list that are not secret (as NF-020).
- Conversations are persisted by default (decision D5) with a one-click off switch, per-conversation delete and export, and 90-day retention of archived conversations after their last activity.
- The store is private per-user storage, outside every workspace, so a cloned repository cannot inject conversations; owner-only permissions (ADR 0064 E-01 path on Windows until the credential store lands); bounded sizes; no secrets in exports by default.
- A conversation of workspace A opened in workspace B shows history but cannot attach resources or start runs against A's roots.
- The AI debugger-control exclusion, AG-006 and AG-012 gates, external agent gating (D11 of the agentic plan) and every Services and database gate are unchanged.

## 12. Non-goals

No separate application modes; no AI-specific docking, tab or layout infrastructure; no second agent subsystem; no new executable extension runtime; no external agent protocol; no remote targets; no change to accepted access policies; no automatic multi-agent planning in Phase 4; no change to the frontend architecture (ADR 0044) or to the frozen WebView workbench.

## Amendment 2026-12-24: external-agent MCP dogfooding pilot

Show an external dogfooding driver through the existing Agents view, with host-established external origin, session state, authorisation, activity, evidence and stop/revoke controls. Do not create an external-agent session store, conversation engine or model provider. External inference is outside Sorite and its cost is unknown, not zero; host tool budgets still apply. Respect `sorite.ai` enablement and disable/drain lifecycle; the explicit pilot is not a hidden AI-on bypass. See [external-agent dogfooding](./external-agent-dogfooding.md).


## Amendment 2026-12-25: agent, skill and capability management

The owner requested the [management specification](./agent-skill-capability-management.md). P4-035A adds registered AI menu navigation, agent definitions, skill/instruction inspection, capability and connection views. Keep the existing Agents tool window for live runs and approvals and Sessions for conversations; no replacement or second layout/runtime. The new views follow sorite.ai enablement, lazy discovery and existing invalidations. AW-013 measures and AW-014 reviews them.
