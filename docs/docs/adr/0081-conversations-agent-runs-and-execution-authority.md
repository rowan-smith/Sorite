# 0081: Conversations, agent runs and execution authority

- Status: **Accepted** by the owner on 2026-12-19 at the AW-010 checkpoint ([ledger](../roadmap/agentic-workbench-validation.md#aw-010)), including all previously approved decisions and security requirements. Before: accepted in principle (2026-12-12, decisions D1 to D11), proposed (2026-12-12). Implemented in AW-005 to AW-009.
- Date: 2026-12-12
- Builds on [0026](./0026-ai-tools-and-agent.md) (AI tools and agent), [0053](./0053-caller-identity-and-access-classes.md), [0054](./0054-subsystem-ownership.md), [0056](./0056-ai-platform-and-interoperability.md), [0058](./0058-unified-proposals.md) and [0076](./0076-bounded-agent-sessions.md) (bounded agent sessions, accepted in principle); specification: [Unified agentic workbench, sections 3 and 4](../architecture/platform/agentic-workbench.md#3-entities-and-terms)

## Context

Today the core's AI session holds one chat and at most one agent run per window, and chat history is written to one file only when the opt-in `[ai] keep_history` setting is on. The owner asked for many persistent conversations, listed, searched, archived and reopened, each opening as a tab, with agents that keep running when their tab closes and a resumed conversation that never inherits expired or revoked permissions. ADR 0076 already defines the authority side (agent sessions under charters). What is missing is the persistent record, its relation to runs and authority, and who owns each lifecycle.

## Decision

1. **Five distinct entities**: conversation (persistent history), agent run (one model loop, `ide_ai::run`), agent session (ADR 0076 authority, one per run), delegated task (a child run under its parent's charter and budgets) and workspace resources (owned by their subsystems). Views display them and own none of them.
2. **A conversation store subsystem** (ADR 0054) in the core's AI host owns conversations: created lazily on first use, never when AI is disabled; private per-user storage outside every workspace; append-only turn chunks with per-conversation and total size bounds; archive, delete, retention and export. It is not a field on `Ide` outside the subsystem allow-list rules.
3. **Persistence carries no authority.** A conversation stores turns, references, the model choice and run summaries, never a charter, grant or token. Reopening or restoring a conversation starts nothing.
4. **Resume is a new run.** Continuing a conversation starts a new agent run with bounded history as context, previewed and shared under the existing grants. Any authority needs a new charter approved in first-party chrome (ADR 0076 D10: no reusable charters).
5. **Lifecycles are owned by services.** The AI host owns runs; the agent session subsystem owns authority; subsystems own resources. Closing a tab, hiding a window or restoring a layout never starts, stops or changes a run. Runs end by outcome, explicit action, ADR 0076 revocation triggers, AI being disabled, or shutdown (then shown as interrupted, never resumed).
6. **Bounded concurrency.** The AI host holds a bounded set of runs keyed by `RunId` (defaults approved as decision D6: 2 live runs per workspace, 4 in total, 1 delegated child per run), and **at most one run per root may hold state-changing classes**. ADR 0076 aggregate budgets and the global limit of one agent-owned debug session apply across all runs.
7. **Changes stay proposals.** Agent changes are proposals bound to base revisions and file versions (ADR 0058); stale proposals are shown as stale and never rebased silently. Each run records the workspace revision vector it read so views can show when it is out of date.
8. **Indicators are derived** from run and agent session state, never stored as truth in the conversation.

## Alternatives considered

- **Persist the agent session with the conversation** so work resumes after restart. Convenient; carries authority across time and restarts, against ADR 0076 and the brief.
- **Keep one global chat history file.** Already exists; cannot list, archive or associate conversations.
- **Store conversations in the workspace** (`.sorite/`). Shareable through the repository; a cloned repository could inject history that looks like the person's own. Rejected.
- **Let tabs own their runs.** Simple mental model; closing a tab would kill work and restoring would restart it.
- **Unbounded parallel agents.** Matches some tools; multiplies resource use and conflicts without a demonstrated need.

## Consequences

- `ide_core::ai_session` moves from a single `Agent.run` to a bounded run set, and gains a conversation store; NF-020's single-chat model is generalised (AW-005, AW-006).
- The existing history file is migrated into one conversation on first use.
- Conversations persist by default (owner decision D5, 2026-12-12): private local storage, one-click off switch (the existing `[ai] keep_history` setting), per-conversation delete and export, archived conversations kept 90 days after last activity.

## Validation

AW-005 and AW-006: store tests (bounds, corruption, retention, owner-only permissions, migration), concurrency tests (limits, one state-changing run per root), authority tests (resumed and restored conversations hold no rights; charter required again), lifecycle tests (closing views never stops runs; shutdown marks interrupted), and AI-disabled tests (no store, no thread, no file opened).

## Implementation notes (AW-005)

- The store is the `ConversationStore` subsystem (`ide_core::conversation_store`), an `Option` on `Ide` opened by the AI workbench's activation (AW-004) and dropped when AI is turned off; `Invalidation::Conversations` (vocabulary 1.20) says it changed. The AI host's API is on `Ide` (`conversation_start`, `conversation_append`, `conversation_turns`, rename, archive, delete, search, export, `conversation_set_model`, `conversation_note_run_start`).
- `[ai] keep_history` now defaults to on (decision D5) and is the off switch: off keeps conversations in memory.
- A conversation's record has no field for authority; a test checks that no grant, charter or token is stored and that a conversation from another workspace is history only.
- Writes are synchronous and bounded (one chunk of at most 512 KiB and one small record per turn) on the owner thread; AW-013 measures them.
- AW-013 moved them (`ide_core::conversation_writer`): the store hands a change to one writer thread, which keeps the same files, order and flushes. At most 8 MiB waits; past it the caller waits for the disk. A message that cannot be written is no longer refused: it stays in the conversation, the person is told, and it is tried again with the next change and when Sorite closes. A crash or a power cut can lose the messages that were still waiting, normally a few milliseconds' worth. Text search has a thread of its own, which ends when the search is replaced or closed.

## Implementation notes (AW-006)

- The AI host's single agent run became a bounded set (`ide_core::ai_session::agent_runs`): runs keyed by `RunId`, each optionally linked to a conversation, with the folders and their epochs when it started (its revision vector; `agent_stale` says when one changed). The assistant view acts on the *focused* run; `agent_focus` changes it and never starts or ends one.
- Limits: decision D6 defaults (2 live per workspace, 4 in total) within hard bounds of 4 and 8; a start past them is refused with a reason. Ended runs stay listed up to 16.
- One writer per folder: a run started with `writes` that shares a folder with a live writer is refused with that run (`StartRefusal::Writer`), so the person can end it, wait, or take over (end, then start). A read-only run's tools are refused every class but queries and events, agent session operations included.
- Resume is `Ide::conversation_run`: a new run whose objective carries the newest 8 turns (at most 8 KiB) of the conversation, marked as context that grants nothing; no agent session or approval of an earlier run carries over.
- A run linked to a conversation writes a summary turn when it ends; at shutdown and when AI is turned off, live runs are written as interrupted before the store closes. Views have no API that ends a run.
- Not done here: delegated child runs (no delegation exists yet; the D6 bound of one child per run applies when it does), the Agents window (AW-009), and owner-thread timing with two runs (AW-013).

## Implementation notes (AW-008)

- A conversation's model (`conversation_set_model`) is used for every request of its runs: `ide_ai` resolves a chosen configured model (`AiRegistry::route_to`, `AiService::prepare_request_to`, `AgentRun::start_to`); an unknown model is refused, nothing falls back.
- History consent (W14): a run that carries a conversation's history is refused with `StartRefusal::History { destination, turns }` until the person agrees in a first-party dialog (`Ide::conversation_allow_history`, checked against the current destination). The agreement is kept in memory per conversation (at most 64), never stored with the conversation, and cleared when AI is turned off; a new model or endpoint asks again.
- A new conversation exists from its first send (`Ide::conversation_new_run`); if its run cannot start, the conversation is not kept.

## Implementation notes (AW-009)

- The chat (NF-020's single chat) answers in a conversation: `Ide::chat_bind` points it at one (refused while an answer is written) and loads that conversation's latest question and answer pairs as its history; `Ide::chat_send` sends an approved preview in it, creating the conversation from the first question. Questions, answers and the chat's review notes are conversation turns; the single legacy history file is no longer written while the chat is bound (it is still read for an unbound chat, as the WebView uses it).
- Binding grants nothing: the chat's requests still go only through the exact preview the person approves.

## Owner decision (2026-12-12)

Accepted in principle with the [agentic workbench plan](../roadmap/agentic-workbench.md#owner-decision-2026-12-12), approved as recommended (decisions D1 to D11). Formal acceptance at the AW-010 checkpoint.
