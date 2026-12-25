---
title: AI platform
sidebar_label: AI platform
---

# AI platform

:::info[Status]

[ADR 0056](../../adr/0056-ai-platform-and-interoperability.md). **Existing** since PF-015: the registries (model providers, agents, tools and context, workflows), one run state machine owned by the core, and the interoperability seam with synthetic adapters in tests. The provider trait, grants, sealed previews, the agent loop and its limits, and review of AI edits are older ([AI boundary](../ai.md), ADRs 0008 and 0024 to 0026). **No external agent or tool protocol is selected and no real adapter ships.**

:::

AI becomes a consumer of the same registries as everything else. A model, an agent, a tool, a context source and a workflow are each a registered item with an origin, a class and limits. The model side still only ever sees data that an authorised call returned.

## Shape

```mermaid
flowchart TB
  subgraph surface[AI surfaces]
    chat[Chat and inline]
    wf[Workflows]
    ag[Agents: built in or external]
  end
  subgraph ai[ide-ai: orchestration, no file or process access]
    svc[Service: routing, previews, grants, scheduling, audit]
    loop[Agent runs]
    interop[Interoperability adapters]
  end
  subgraph core[ide-core]
    access[Access check]
    caps[Capability registry: queries, tools, context sources]
    cmds[Commands]
    tx[Proposals and review]
    ev[Invalidations]
  end
  models[Model providers]
  extern[External agents and tool servers]
  surface --> svc --> models
  loop --> access --> caps & cmds
  caps -- changes --> tx
  ev -- filtered --> loop
  interop <--> extern
  interop --> access
```

`ide-ai` keeps its rule: no dependency on the core, no files, no processes. It reaches the IDE only through the host traits, which are now backed by the capability registry.

## Registration

| What | Registry | Contributed by | Notes |
|---|---|---|---|
| **Model providers** | Providers (model) | Built in (OpenAI-compatible, Anthropic, local); settings for new endpoints; extensions for new wire formats | The `AiProvider` trait (Existing). The closed `ProviderKind` becomes a registry keyed by id. |
| **Agents** | Agents | Built in (Sorite's loop); external agents through an adapter | An agent is a driver that plans and calls tools. Every driver is bound by the same run limits and approvals. |
| **Tools** | Capabilities (tool) | Any subsystem; extensions; external tool servers through an adapter | Schema, class, budget, origin. The eleven existing tools register first, unchanged. |
| **Context sources** | Capabilities (context source) | Any subsystem; language providers (the `ai_context` role); extensions | Can list candidates with a cost estimate, and fetch one. |
| **Workflows** | Workflows | Built in; settings; extensions (data only) | An instruction template, a context recipe, an answer kind and an allowed tool list. The eleven existing commands become data. |

## Controlled access to the IDE

Every row is reached through a registered query, tool or command. "Proposal" means the result is a reviewed change, never a direct write.

| Area | Queries (read) | Actions | Events |
|---|---|---|---|
| Editor | Selection, document ranges, caret context, open documents | Proposal: text edits | Document revision moved; active editor changed |
| Language intelligence | Definitions, references, implementations, hover and type, outline, workspace symbols, call and type hierarchies, diagnostics, inspections, available code actions | Proposal: rename, apply a code action, organise imports, format | Diagnostics changed; semantics changed |
| Semantic indexes | Symbol and reference search, project and dependency graph (Phase 4 indexes when they exist) | none | Index state changed |
| Refactoring | Preview of a refactoring | Proposal only, through the transaction engine | |
| Debugging | Snapshot of the paused program (stack, scopes, observed values), breakpoints list. Needs the debugger grant. | None by default. Debugger control stays excluded ([ADR 0026](../../adr/0026-ai-tools-and-agent.md)); changing that is an owner decision. | Stopped, continued, ended |
| Predictive debugging | The deterministic prediction and its evidence | none | Prediction changed |
| Testing | Discovered tests, results, coverage summary | Privileged: run a configured test task, with approval | Run finished |
| Build systems | Targets, task list, last results, compiler diagnostics | Privileged: run a configured task, with approval | Run finished |
| Terminals | Bounded recent output of a terminal the user shares. Needs the runtime sensitivity grant. | None. No shell tool. | Terminal exited |
| Version control | Status, diff, history, annotation through the provider-neutral interfaces | Proposal: staged change sets and commit messages for the user to apply. No commit, push or rebase. | Status changed |
| Tasks | Configured tasks and runs | Privileged: run, with approval of the exact plan (Existing) | Run state changed |
| Workspace state | Roots, files (anchored reader), search results, recent files | Proposal: create, move, delete files | Explorer changed |
| Extension capabilities | Whatever extensions register | As registered, by class | As registered |

The exclusions in `ide-ai/src/tools.rs` stay as the default: no shell, no arbitrary commands, no environment changes, no version control writes, no installing or publishing, no security settings, no debugger control.

## Typed events and hooks

- AI consumers subscribe to the core's [invalidations](./shared-contracts.md#3-typed-invalidation-events), filtered by what the run may query. Events carry identity only; the run then issues a query.
- **Hooks are declarative triggers, not callbacks.** A workflow may declare `when` conditions such as "debugger stopped", "task failed", "diagnostics appeared in the active document". When one fires, Sorite **offers** the workflow (a suggestion in the interface). It does not send anything to a model until the user accepts or has granted that workflow a standing opt-in, scoped and expiring like the inline opt-in today.
- No hook runs on the typing path. Inline suggestions keep their debounce and their explicit opt-in (Existing).

## Context discovery, selection and budgeting

```mermaid
flowchart LR
  need[Request or workflow recipe] --> disc[Discover: ask context sources for candidates and estimated size]
  disc --> rank[Select within the budget: required first, then by recipe weight]
  rank --> fetch[Fetch through authorised queries]
  fetch --> red[Redact and bound at the boundary]
  red --> prev[Sealed preview with provenance and omissions]
  prev --> send[Send after approval or under a grant]
```

- Each context source reports candidates and an estimated size without fetching content.
- Selection is deterministic for a given state, so a preview can be reproduced and tested.
- The budget (`ContextBudget`, Existing) is divided by the recipe; what did not fit is listed as omitted, never dropped silently.
- Every item carries provenance: file and revision, provider, repository and revision, or the contributing extension.
- Redaction and the outbound path policy apply once, at the boundary between the registry and `ide-ai`, not inside each source.

## Structured code modification

- A model's change request becomes a `Proposal` in one of two ways: a **semantic action** (rename this symbol, apply this code action), which the language service computes; or an **edit plan** (Existing), validated against document revisions.
- Semantic actions are preferred where they exist, because they are correct by construction and smaller to review.
- Proposals may include file operations.
- Review, preflight, undo and the journal are the transaction engine's (Existing). AI cannot apply a proposal; only the user can.

## Agent lifecycle and orchestration

```mermaid
stateDiagram-v2
  [*] --> Planning: user starts a run
  Planning --> AwaitingPlanApproval
  AwaitingPlanApproval --> Running: user approves scope and plan
  AwaitingPlanApproval --> Cancelled
  Running --> AwaitingTool: tool call authorised
  AwaitingTool --> Running: result or typed error
  Running --> AwaitingApproval: privileged call or proposal
  AwaitingApproval --> Running: approved or declined
  Running --> Completed
  Running --> BudgetExhausted
  Running --> Failed
  Running --> Cancelled: user, permission change, workspace switch
```

- One orchestrator in the core session owns runs (today each frontend holds and polls the AI session). Frontends render state and forward choices.
- A run has an identity (`Caller::Agent`) and limits: iterations, tool calls, tokens, context bytes, tool output bytes, wall time, files, cost (Existing `AgentLimits`).
- The run's grant is bound to the workspace root, permission epoch, provider, model and endpoint (Existing). Any change ends the run.
- Concurrent runs are bounded by the scheduler (Existing) and by per-caller limits on the owner thread.
- External agents plug in as a **driver**: the adapter translates between the agent's protocol and Sorite's run. The external agent proposes tool calls; Sorite authorises and executes them. It never receives a handle to the core.

## Streaming, cancellation and progress

- Model output streams as typed events into a bounded buffer (Existing `StreamEvent`); the interface is told by `Invalidation::Ai` and pulls.
- One `CancelToken` per run, with hooks that abort blocked network I/O (Existing behaviour, shared type). Cancelling a run cancels its pending tool calls.
- Tools report progress as bounded, structured status (stage, counts), not free text streams.
- Deadlines apply to every tool call; a time-out is a typed result the model can see.

## Permissions, caller identity and approvals

| Rule | Status |
|---|---|
| Everything is denied unless the user granted it; grants are scoped to workspace, epoch, provider, model, endpoint, operation, paths and expiry | Existing |
| The exact outbound request is previewed and sealed to the approval | Existing |
| A tool's class is assigned by the host from its registration and the contributor's permissions, never self-declared at call time | Proposed |
| Privileged calls need approval of the exact plan, bound to a fingerprint and epoch | Existing for tasks; generalised |
| Contributed tool descriptions and outputs are untrusted text: bounded, attributed in the plan and the review, framed as data to the model | Proposed |
| A contributed tool cannot see the conversation, the grants, other tools' results or the provider credentials | Proposed |
| AI is optional: with it disabled, every other feature works | Existing |

**AI cannot bypass** workspace trust (execution needs a trusted root), sharing permission (content leaves only with external sharing allowed), transaction validation (changes are proposals) or user approval (privileged calls and applying proposals), because the registry is the only way in and the access check runs inside it.

## Interoperability with external agents and tools

Interoperability is an **architectural requirement**: Sorite must be able to work with third-party AI providers, agents and tool ecosystems without redesign. The protocol choice stays deferred.

The requirement is met by four properties of the design:

| Property | Why it gives interoperability |
|---|---|
| Tools and context sources are described by JSON Schema with stable ids, versions and classes | This is the common denominator of current tool-calling and agent protocols, so an adapter is a translation, not a redesign. |
| Adapters are a defined seam in `ide-ai` with two directions | **Outward:** Sorite exposes selected registry entries to an external agent, which becomes a caller with its own identity and grants. **Inward:** an external tool server's tools are registered with origin External, class assigned by the host, descriptions treated as untrusted. |
| Agents are drivers behind one run lifecycle | An external agent is bound by the same limits, approvals and audit as the built-in loop. |
| Model providers are a registry keyed by id | A new wire format is a provider registration, not an edit to a factory. |

Constraints on any adapter:

- It runs behind the access check; an external caller can never do more than a user-approved scope allows.
- An outward endpoint is off by default, local only unless the user configures otherwise, and visible while active.
- Inward tools need the same consent as an extension with network or process permissions.
- Each adapter's protocol is chosen by a proposed ADR when it is built, evaluated against these constraints. Until then no protocol is a dependency of the core.

:::info[Built so far]

- Tools and context sources are registered capabilities (PF-009).
- PF-015: model providers are entries keyed by kind (`ide_ai::providers`); the eleven commands are workflow entries (`ide_ai::workflows`); Sorite's loop is the built-in agent entry (`ide_ai::agents`); every AI run is in one run table (`ide_ai::run`) in the AI session that `Ide` owns and polls.
- The seam (`ide_ai::interop`): an **external tool source** and an **external agent** are data-only traits; a model provider adapter is a provider entry with origin External. The AI session drives external agent runs on the owner thread: the host builds the run's `Caller::Agent`, each tool call is a capability call, each change is a proposal for review, at most 16 requests a turn, run limits and cancellation from the run table. Calling an external tool needs the folder's sharing permission and its output is framed as data.
- **Tool schemas (036).** An external tool's input schema is untrusted data, checked when the tool is listed: a JSON object describing an object, at most 16 KiB and 12 levels deep, and only the supported subset of JSON Schema ([ADR 0092](../../adr/0092-ai-adapter-isolation-and-workflows.md) amendment 3). Every keyword is an annotation (`title`, `description`, `default`, `examples`, `format` and the like) or a constraint the host enforces on the arguments before sending (`type`, `enum`, `const`, `properties`, `required`, `additionalProperties` true/false, `items`, numeric bounds, string and array lengths), at every depth. A schema with any other keyword (`pattern`, `oneOf`, `$ref`, `patternProperties`, a vendor keyword...) is refused and the tool is not offered, so an accepted schema never implies a check that does not happen. Schemas are never fetched or resolved. The source must still treat its input as untrusted.
- **Context sources (036).** 21 registered sources. Besides files, selection, code, symbols, problems (diagnostics and inspection results), search, projects, task results, artifacts and debugger state: version-control changes, history and the annotation of an open file; test results, coverage and profiles; the definitions or references list the person opened; the hovered symbol's documentation; the project's Markdown pages; and a project's manifests, lockfiles and dependency graph. Each reads what the core already holds (a language server's or provider's answer), never runs or fetches anything, is bounded, shares a path only through the one outbound path policy, and carries the revision it was read at. The core interprets no language for them.
- **Adapter isolation (F-2, Phase 3 036).** The host wraps every registered adapter in `ide_ai::isolation` (`IsolatedAgent`, `IsolatedToolSource`): the adapter's trait methods run on its own thread, and the owner thread only does `try_send`/`try_recv` on bounded queues (64 commands, 64 outputs). The worker asks an agent for a request only while the queue to the owner has room (a flooding adapter is throttled at the source), polls a tool source only while it has calls open, and sleeps when idle. Agent requests carry the run's epoch, so anything from a cancelled or earlier run is dropped; tool results for cancelled calls are dropped. A full command queue is refused at once ("not responding"); a stalled agent's run still ends by cancellation or its wall-clock limit. A tool source lists its tools on its thread (the host waits at most 10 s, then it offers none). Closing the AI session releases every adapter. Sizes are bounded on the worker before anything is queued (messages 4 KiB, tool-call arguments 16 KiB, proposals 4 MiB, 4 MiB of waiting requests per agent, results 32 KiB, 16 open calls per source; full table in ADR 0092). **Threads are not a sandbox:** they share the process, its memory, files and permissions, and a thread stuck inside an adapter cannot be reclaimed. Production external adapters must use a separately approved out-of-process host. The proposal for that host is [ADR 0093](../../adr/0093-out-of-process-ai-adapter-host.md) (proposed; nothing implemented, no external protocol selected).
- Proven with synthetic adapters only (`ide-core/tests/ai_interop.rs`, `ide-ai/tests/providers.rs`): no role reads without sharing, writes outside a reviewed proposal, runs a process, approves its own request, acts after cancellation or floods the owner thread; a prompt-injection corpus changes no grant or approval.
- Not built: consent prompts for registering an adapter (no adapter is shipped, and registration is a host API), workflow `when` triggers, outward exposure of the registry to an external agent over a protocol.

:::

## What changes for existing code

| Today (Existing) | Becomes |
|---|---|
| `ToolInput` and `ContextRequest` enums in `ide-ai`; a `match` in `ide-core` | Registered descriptors with native handlers; the same eleven of each, same behaviour |
| `AiCommand` enum and eleven command ids | Built-in workflow descriptors (done; the enum remains a typed handle for the wire and menus) |
| `ProviderKind` and `default_factory` | Provider registry keyed by id (done) |
| `AiSession` held and polled by each frontend | Owned and polled by the core session (done, PF-015) |
| `ToolAccess`, `Operation` | The shared access classes |
| Tool ids of the working name | `sorite.*` (aliases removed by the 2026-12-17 hard rename) |

## Amendment 2026-12-24: external-agent MCP dogfooding pilot

The owner requests a bounded development-only outward MCP adapter, using the existing `ide_ai::interop::ExternalAgent` seam, host-established run/session identity, canonical tool registry, access checks and proposal/evidence lifecycle. See [external-agent dogfooding](./external-agent-dogfooding.md) and proposed [ADR 0112](../../adr/0112-external-agent-mcp-dogfooding.md). No production external adapter or inbound tool source, new model provider, general command dispatcher or executable extension runtime is approved. The existing synthetic adapter isolation and ADR 0093 production gate remain; protocol code belongs in the development adapter, not the core.


## Amendment 2026-12-25: agent, skill and capability management

P4-035A adds [agent, skill and capability management](./agent-skill-capability-management.md) as a read-mostly projection of the shared AI/capability registries and host-known connection state. Scoped instructions and skills are bounded untrusted context with explicit reviewed selection, not tool authority or a second model loop. No production host or inbound MCP approval.
