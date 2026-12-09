# 03. AI integration and IDE hooks

- Audit: Platform Architecture and Extensibility Audit, workstream C
- Pinned commit: `31db36cf45f9bdaf9911dc76a7c47f4102c9c910` (branch `claude/project-thread-yyz7ay`)
- Method: read-only inspection of `crates/ide-ai`, the AI modules of `crates/ide-core` and the frontend adapters. No provider was called.

## Answer first

The AI boundary is the most disciplined part of the code base for **safety**: the AI crate never touches files or documents, everything it sees is requested from the host as data, every send is previewed and bound to a grant and a permission epoch, edits come back as reviewable proposals, and there is deliberately no tool for shells, version control writes or debugger control.

It is not yet a **platform capability**. Context sources and tools are closed enums compiled into `ide-ai`; the hooks into the IDE are a fixed list written by hand inside the core; nothing lets an extension, or a first-party feature outside the AI modules, offer a tool or a context source; and there is no event path at all. AI today is a well-guarded feature with eleven tools, not a consumer of general IDE contracts.

The distinction the owner asks for (passive events, read-only queries, commands, proposed changes, privileged actions) is half present: `ToolAccess` already separates read, debugger read, propose and execute. Generalising that classification and applying it to all consumers, not only the agent, is the main recommendation.

## What exists

| Piece | Where |
|---|---|
| Provider trait, text and typed streaming, cancellation | `AiProvider` (`crates/ide-ai/src/lib.rs:311`) |
| Adapters: Anthropic Messages, OpenAI Chat Completions and compatible, local loopback | `anthropic.rs`, `openai.rs`, `ProviderKind` (`registry.rs:144`) |
| Routing by purpose, lazy clients, injected factory and secret lookup | `AiRegistry`, `ClientFactory` (`registry.rs:225-260`) |
| Host boundary: scope, sharing check, typed context requests | `AiHost`, `ContextRequest` (`host.rs`) |
| Grants: workspace, epoch, provider, model, endpoint, operation, path scope, expiry, single use | `permission.rs` |
| Service: prepare, sealed preview, send, scheduler limits, audit log without content | `service.rs` |
| Tools: definition, strict validation, authorisation, host execution | `tools.rs` (`ToolDef`, `ToolInput`, `ToolAccess`, `ToolHost`) |
| Agent loop with limits on iterations, tool calls, tokens, wall time, files and cost | `agent.rs` (`AgentLimits`) |
| Core as host: context, tools, edit proposals, session orchestration | `crates/ide-core/src/ai_host.rs`, `ai_tools.rs`, `ai_edit.rs`, `ai_session.rs` |
| Decisions | [ADR 0008](../../docs/adr/0008-ai-boundary.md), [0024](../../docs/adr/0024-ai-adapters-and-context-engine.md), [0025](../../docs/adr/0025-ai-editor-workflows.md), [0026](../../docs/adr/0026-ai-tools-and-agent.md) (all Proposed, all implemented) |

## Findings

### C-1. The safety model is strong and should be the template for extensions (strength)

- `ide-ai` has no Sorite dependencies and no file access. It receives `ContextItem` values from the host (`host.rs`).
- `Grants::grant` refuses `ExecuteTool` and `WriteFiles` outright (`permission.rs`, `NotGrantable`), so those operations cannot be granted by accident.
- A grant is tied to the permission epoch; any trust change invalidates it ([security.md](../../docs/architecture/security.md)).
- Tool arguments are deserialised with `deny_unknown_fields` into typed inputs; outputs are bounded per tool (`ToolLimits`).
- `ToolHost` re-checks permission when a call starts and when its output is returned.
- Edits become `EditProposal` values with `ProposalSource::Ai` and go through the same review and transaction engine as language-server edits (`crates/ide-core/src/transaction.rs:47`).
- Running a task needs the user's approval of an `ExecutionPlan` bound to a fingerprint and epoch (`tools.rs:291`).

Extensions will need exactly this: typed requests to a host, scoped grants, epochs, proposals instead of writes. It should be lifted out of the AI modules and shared, not reinvented (see 04).

### C-2. Hook coverage against the owner's list

Legend: **Query** is a read the AI side can request. **Tool** is callable by the agent. **Event** is a pushed notification. **Action** is anything that changes state.

| IDE area | Today | Evidence | Gap |
|---|---|---|---|
| Editor content and selections | Query: `Selection`, `Document`, `Caret`, `SymbolAt`, `File`. Tool: `read_range`, `list_files`, `search_text` | `host.rs` `ContextRequest`; `tools.rs:156` | None for reads |
| Document changes | None | | No event. The core already has a bounded per-document change feed with revisions for editor replicas (`crates/ide-core/src/replica.rs`); nothing else can subscribe to it. |
| Semantic indexes and symbol graphs | Tool: `definitions`, `references` at a position. Query: `Projects` | `ai_tools.rs:643-646` | No workspace symbols, outline, hierarchies, hover or type information, although the core has all of them since Phase 3 012 (`semantics.rs`, `symbols.rs`, [ADR 0041](../../docs/adr/0041-advanced-semantic-intelligence.md)). No persistent index exists yet (Phase 4). |
| Diagnostics and inspections | Query and tool: `Diagnostics` | `ai_tools.rs:645` | No event when diagnostics change; inspections and their fixes (`inspections.rs`) are not exposed. |
| Refactoring and code actions | None | | The model can only propose raw text edits (`ProposeEdit(EditPlan)`). It cannot request a rename, an extract or a quick fix, which the language server would do correctly and which already produce reviewable proposals. |
| Debugger sessions, breakpoints, stack frames | Query and tool: `DebugSnapshot` behind its own grant | `Operation::ShareDebuggerState` | Read-only by design (ADR 0026 excludes debugger control). No breakpoint list, no events on stop. |
| Predictive debugging | Command: `ExplainPrediction` | `ide-ai/src/commands.rs:8` | Covered as a fixed workflow. |
| Test execution and results | Query: `TaskResult`. Tool: `task_results`, `run_task` with approval | | Tests are task output today; a test contract arrives in 026. |
| Build systems and compiler errors | Same as tests, plus `ExplainBuildFailure` | | Adequate for now. |
| Terminal sessions | None | | Deliberate for execution. Reading terminal output is also absent. |
| Workspace changes and Git diffs | Query: `GitChanges` | `host.rs` | One fixed query. History, blame and per-file diffs from the provider-neutral VCS layer are not exposed, although the contract table lists "AI context" as a consumer of `sorite.vcs.history`. |
| Extension-provided tools and context | None | `sorite.ai.context` and `sorite.ai.tools` are Unsupported until Phase 3 036 (`contracts.rs`); the `AiContext` provider role has "No methods yet" (`provider/mod.rs:109`) | The whole area. |

Summary: reads of editor state are well covered. Events do not exist. Semantic actions (refactorings, fixes) are not reachable. Nothing is contributable.

### C-3. Tools and context sources are closed enums in the wrong crate (P1)

- `ToolInput` (`ide-ai/src/tools.rs:156`) is an enum with one variant per tool, and `ToolRegistry::builtin()` builds eleven `ToolDef` values whose ids are `&'static str`. Adding a tool means editing `ide-ai` (definition, input type, parser) and `ide-core/src/ai_tools.rs` (the `match` at `:629-650`).
- `ContextRequest` (`host.rs`) is likewise an enum with eleven variants, answered by a `match` in `ide-core/src/ai_host.rs`.

Effects:

- The AI crate must know every IDE feature that can be a tool. Version control, testing, packages, profiling and documentation lookup (Phase 3 018 to 034) will each need edits in both crates.
- A language provider cannot contribute a tool ("list this crate's features", "resolve this Python import") or a context source, which is what the planned `sorite.ai.context` role is for.
- An extension cannot contribute either.

The four-part structure in `tools.rs` (description, validation, authorisation, execution) is the right design. It needs to be data-driven: a registry of tool descriptors, each with a JSON schema, an access class, limits and a handler, populated by first-party subsystems at start-up. The built-in eleven become the first registrants. The same applies to context sources. Phase 3 036 is where this is scheduled; the audit's point is that it should be designed as the general capability registry of 04 and not as an AI-only mechanism.

### C-4. There are no passive events (P1, depends on 04 D-2)

The AI session is polled (`AiSession::poll`, `ai_session.rs:695`) and pulls context when the user acts. That is correct for user-initiated chat. It rules out, by construction:

- reacting to a debugger stop, a failed build or a failed test without the user pressing a button;
- keeping any derived AI state (summaries, embeddings, caches) fresh as documents change;
- agents that wait for a task to finish other than by polling every 100 ms (`TOOL_POLL`, `ai_session.rs`).

Events are also where over-exposure is most likely, so they should arrive with the permission classification in place, not before. The underlying problem is that the core emits no typed events for anyone (01 A-7, 04 D-2).

### C-5. Action classes exist for agent tools only (P1)

`ToolAccess` has `Read`, `Debugger`, `Propose`, `Execute` (`tools.rs:33`). `Operation` has `ShareSelection`, `AutomaticCompletion`, `ShareDebuggerState`, `AgentRun`, `ExecuteTool`, `WriteFiles` (`permission.rs`). Commands have `CommandPermission::{None, Trusted}` (`ide-core/src/commands.rs:129`). Workspace trust has `Permission::{WorkspaceExecution, ExternalSharing}` (`ide-core/src/trust.rs:41`).

These are four vocabularies for one question: what kind of access is this? Mapped to the owner's five classes:

| Owner's class | Closest today | Missing |
|---|---|---|
| Passive events | none | whole class |
| Read-only queries | `ToolAccess::Read`, `ContextRequest`, `Operation::ShareSelection` | sensitivity levels beyond the single debugger case (for example terminal output, environment, history) |
| Commands | `CommandPermission`, not reachable from AI | an AI path to run a registered command with the user's consent |
| Proposed changes | `ToolAccess::Propose`, `EditProposal` | resource operations (create, move, delete files) as proposals, which the core supports (`resources.rs`) but AI cannot request |
| Privileged actions | `ToolAccess::Execute` for configured tasks only | everything else is refused by omission, which is the correct default |

A single classification, defined once and attached to every contract method, lets the same rule decide for an AI tool, an extension call and a first-party command. It also makes "AI providers should not receive unrestricted access to internal IDE state" checkable: a provider only ever receives what a query of an allowed class returned.

### C-6. Provider extensibility is adequate; protocol commitment is low (strength, P3 to extend)

- `AiProvider` is a small trait; providers are created through an injected `ClientFactory`, so tests and alternative builds can replace them.
- `ProviderKind` is closed at four values. In practice `OpenAiCompatible` and `Local` cover most servers by configuration.
- Sorite has not committed to an external tool or agent protocol. Tool specs are JSON Schema (`ToolSpec`), which is what such protocols carry, so an adapter that exposes the tool registry to, or imports tools from, an external protocol could be added later without changing the core. The audit recommends keeping it that way: decide nothing about external agent or tool protocols until the internal registry of C-3 exists, then evaluate adapters against it.
- Adding a provider with a different wire format requires editing `default_factory` (`registry.rs:232`). A provider registry keyed by a string id would remove that, at low priority.

### C-7. Orchestration is shared by both frontends, but owned by neither the core session nor the AI crate (P2)

`AiSession` lives in `ide-core` and is "shared by every front end" (`ai_session.rs:1`), which avoids duplicated logic. It is, however, held by each frontend beside the `Ide` (`apps/desktop/src/app.rs:188`; `session-host/src/ai.rs:797`) and polled by each (`report_ai_changes`, `session-host/src/ai.rs:777`). Inline-suggestion timing also runs from the adapter (`after_typing` in the same function).

So the wiring of AI into the event loop is written once per frontend. This is small today. It is the same pattern as 01 A-7 and has the same fix: the core session owns its subsystems and reports their changes.

### C-8. AI-specific commands are hard-coded workflows (P2)

`AiCommand` (`ide-ai/src/commands.rs:8`) lists eleven workflows, each with a prompt and a fixed context recipe, mirrored by eleven ids in `ide-core/src/commands.rs`. "Workflows" in the owner's extension table (AI: providers, agents, models, tools, workflows) are therefore closed. A workflow is naturally data: an instruction template, a list of context requests and an answer kind (`Instruction`, `Answer` in `service.rs`). Making first-party workflows data would open them to extensions with no new execution model. This fits Phase 4 (P4-033, P4-034).

### C-9. Redaction and outbound policy are per subsystem (P2, see 05)

Secret redaction exists in `ide-ai` (`context.rs`, `endpoint.rs` `Secret::scrub`), in `ide-process` (`output.rs` `SECRET_VALUE`) and in core task and VCS code. Outbound HTTP exists twice with separate policies: `ide-ai/src/http.rs` and `ide-schemas/src/fetch.rs`. Once tools and context become contributable, one redaction and one outbound policy must sit at the boundary, not inside each feature.

## What "AI as a platform capability" would mean here

Stated as properties that can be checked, not as a design:

1. Any subsystem (first-party or extension) can register a **query**, a **tool** or a **context source** with a schema, an access class and limits. The agent, chat and inline features discover them from the registry.
2. AI consumers can subscribe to a small set of **typed, coarse events** (debugger stopped, task finished, diagnostics changed for a document, document saved) subject to the same grants as queries.
3. AI can request **semantic actions** (rename, apply this code action, organise imports) that return proposals through the existing review path.
4. Every call is classified, authorised against a grant and epoch, bounded, cancellable, redacted at one place and audited.
5. The model provider sees only the output of authorised calls. No provider adapter can reach `Ide`.

Properties 4 and 5 are already true for the eleven built-in tools. Properties 1 to 3 are the work.

## Summary of findings

| Id | Finding | Priority |
|---|---|---|
| C-1 | Data-only host boundary, epoch-bound grants, proposals, strict tools | Strength |
| C-2 | Reads covered; no events; no semantic actions; nothing contributable | Context |
| C-3 | Tools and context are closed enums spanning two crates | P1 |
| C-4 | No passive event path | P1 |
| C-5 | Four separate permission vocabularies; action classes only for agent tools | P1 |
| C-6 | Provider trait and factory are sound; no external protocol commitment | Strength, P3 |
| C-7 | AI session wired into the loop once per frontend | P2 |
| C-8 | Workflows are hard-coded | P2 |
| C-9 | Redaction and outbound HTTP policy duplicated | P2 |
