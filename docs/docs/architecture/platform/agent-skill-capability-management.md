---
title: Agent, skill and capability management
sidebar_label: Agents, skills and capabilities
---

# Agent, skill and capability management

**Status: accepted.** [ADR 0115](../../adr/0115-agent-skill-capability-management.md) was accepted on 2026-12-26. Built on 2026-12-25 as described here ([evidence and limits](../../roadmap/phase-4-validation.md#p4-035a)); that is not production MCP approval. Chosen files in agent runs ([section 7](#agent-runs)) exist in test builds only.

## 1. Purpose and foundations

See project and personal agent definitions, skills and scoped instructions, choose what Sorite AI uses, and understand what the IDE, its AI and external agents can actually do. The goal is discoverability and control, not another agent runtime.

**Existing at working revision f83eef6e2036641cf50cc80d014fd1cfce681f7f:** Sessions and Agents windows; ide-workbench model/agents.rs with internal/external run and charter rows; ide-core capabilities.rs with CapabilityRegistry::list, tools, context_sources, origin_counters and caller_counters; ai_interop.rs with external_tool_catalogue, external_tool_id and registered external sources/runs; extension enablement and provenance, shared document editor and workspace watchers; repository AGENTS.md, CLAUDE.md and .skills/. P4-034A/B supplies a development-only outward MCP/CLI pilot and analysis leases. P4-035 remains in progress: inspect its delivered contracts before implementation.

**Accepted constraints:** ADRs 0051/0053/0054/0055/0056, 0072, 0076/0077, 0080–0082, 0092/0098 and bounded dev pilot 0112. ADR 0093 production adapter hosting and executable extension runtime remain separately gated.

## 2. Workbench

Register an AI menu/group and command-palette entries through the existing command and presentation registries.

| Entry | Behaviour |
| --- | --- |
| Sessions | Existing conversation window |
| Agent Runs | Existing Agents window, retaining its id, layout, approvals, ownership, stop and audit controls |
| Agents & Skills | Searchable management surface with Definitions, Skills and Instructions |
| Capabilities | Searchable registry and consumer projection |
| MCP Connections | Connection and exposure inspector |
| Model Providers | Existing provider settings |
| Permissions & Trust | Existing first-party authorisation and trust surfaces |

Reuse a shared list/detail component, existing tab/dock mechanism, tokens and navigation. Distinguish definitions (configuration) from runs (execution); preserve existing Agents window labels/layout compatibility. Support keyboard navigation, focus, filters, accessible status words, light/dark, empty/error/partial states. Closing/restoring a view never starts/stops a run, loads a model or connects a server.

Agents & Skills lists kind, scope/root, name, description, origin, format, validity and selection status. Details show source, applicable instruction chain, revision, declared requested model/tools/skills, unsupported fields and validation reasons. Open the real source in the editor; bundled content is immutable and installed packages use existing replacement/authoring flow. No automatic rewrite or conversion.

A person may explicitly choose an eligible definition and skills for a new Sorite AI request/run via existing request/charter and context preview. Show included/excluded sources and why, with sharing requirements and token/byte cost where available. This does not create a subagent scheduler or grant authority. Existing live run controls stay in Agent Runs.

## 3. Discovery, source identity and compatibility

| Source | Initial support |
| --- | --- |
| AGENTS.md | Root and nested scoped instruction inspection |
| CLAUDE.md | Client-specific instruction inspection, not an assertion of Claude's effective prompt |
| `.skills/<name>/SKILL.md` | Existing repository convention; README index advisory |
| `.claude/skills/<name>/SKILL.md` | Project skills, supported Agent Skills metadata |
| `.claude/agents/*.md` | Project subagent definitions; recognised data fields only |
| Explicitly opted-in user sources | Host-owned configuration and optional recognised local client directories |
| Bundled/installed extension data | Verified installation identity and supported data contribution/lifecycle contracts; new manifest key/version requires normal proposed contract review |

Compatibility references reviewed at planning: [AGENTS.md](https://agents.md/), [Agent Skills](https://agentskills.io/home), [Claude Code skills](https://code.claude.com/docs/en/skills), [Claude Code subagents](https://code.claude.com/docs/en/sub-agents). Pin supported versions/fields at implementation. Use common Markdown and bounded front matter. Show unsupported client-specific hooks, scripts, executable tool overrides, dynamic substitutions, imports and remote resources as inert text; do not execute or resolve them. Legacy/incomplete metadata may be inspected but not silently labelled valid standard skills.

Resolve applicable ancestor instruction files for a selected document/root, outer to inner with nearest applicable rule preferred for conflicts. Show ordered sources and label this as Sorite's supported policy, not exact emulation of every client. Use canonical deepest applicable root consistent with existing ownership. Do not merge conflicting roots, walk outside granted scope, traverse excluded/secret/build directories or follow symlink escapes. Discover known paths with existing workspace/search/watch services where suitable, no second index. User directory discovery is opt-in; do not scan other clients' private state or conversation history.

Stable identity combines kind, provenance, scoped canonical source path or verified contribution id, not just display name. Duplicate names in different scopes stay distinct; collisions are diagnostic, never silently shadow built-ins. Persist bounded choices in host-owned global/workspace settings, not repository authority. Bind reviewed selection to revision/digest, invalidate after edit/rename/delete/disable; do not silently substitute a running agent's instructions. External client use stays unknown unless reported/observed by that client; discovery does not prove Claude or Codex loaded a file.

### Metadata-first loading and bounds

A small typed descriptor contains identity, kind, format, name, description, origin, root/scope, source reference, revision, supported fields, validation state and reasons. Tool references are requirements or restrictions, not grants; resolve to canonical registry ids and show missing/ambiguous/unsupported entries. Do not duplicate source bodies in settings or create a second document store.

Only read bodies on preview or authorised selection. Use safe bounded UTF-8 Markdown/front-matter parsing, no arbitrary YAML tags/aliases or executable deserialisation. Proposed initial safety ceilings (verify and justify in implementation): 512 entries per root, 2,048 total, 16 KiB metadata per file, 128 KiB body, 8 KiB description, 32 directory levels, 32 selected sources per request, 8 MiB retained catalogue data. Independently bound scan candidates, time and total bytes including invalid files; paginate, report truncation and offer targeted refresh. Existing context/token/byte budgets additionally apply. No recursive resource/script loading or silent sending of all skills. No new tokenizer.

## 4. Capability explorer

Project the canonical registry and actual existing admission information.

| Consumer | Meaning |
| --- | --- |
| Sorite | Native IDE/platform capabilities, including non-tool queries and context sources |
| Sorite AI | Tool/context projection for selected model/request/run |
| External agent | Exact outward catalogue offered by selected driver/transport/run; development MCP/CLI today |

Filter by consumer, role, origin, access class, declared language/platform, state and search. Details show qualified id, contract/version, origin, handler kind, role, sensitivity/access class, input schema and output contract where defined, time/output bounds, declared context support and actual external wire name. Use existing bounded origin/caller counters and run audit metadata; label aggregate figures correctly, do not invent per-tool timing or language support. Never expose raw arguments/results, credentials or secret paths.

Distinguish **registered**, **enabled**, **offered**, **supported/ready for selected context**, and **authorised now**. Explain disabled owner, non-tool, absent provider, transport exclusion, missing session, denied trust/sharing, charter/approval requirement, exhausted budget, stale state, loading or unknown. No session means effective authority unknown/not applicable. Target/argument-dependent operations remain conditional until a real request. Use the same host policy and catalogue projection as dispatch, via a side-effect-free read/explanation path. Never test availability by invoking a tool, manufacturing caller identity, reserving budget, prompting approval or duplicating policy. Every actual call and result still passes existing checks.

## 5. MCP connections and tool exposure

Direction is relative to Sorite: outward exposure lets external agents use Sorite; inbound tool sources let Sorite AI consume external tools. CLI is a transport, not an MCP connection; the outward adapter is not a model provider.

```mermaid
flowchart LR
  Agent[External agent] --> Adapter[Dev MCP or CLI adapter]
  Adapter --> Core[Shared registry and access checks]
  AI[Sorite AI] --> Core
  IDE[Native IDE] --> Core
  Core --> Views[Management read models]
  Source[External tool source] -. separately gated .-> Core
```

Show actual host-known registered clients/sources and optionally explicitly inspected recognised configuration metadata. Distinguish configured, disconnected, connecting, connected, failed, disabled, unsupported and unobservable. Details: direction, driver, transport, protocol/version if observed, registered identity, workspace/run scope, exposed/available tools, bounded activity/error summaries and access requirements. A handshake is not model usage; an isolated dev instance is not exposure of a live normal IDE. Unknown external client state stays unknown.

For explicit inspection of recognised project config such as .mcp.json, parse bounded metadata on worker; display source and redacted server name/type. Do not expand variables, resolve credentials, launch commands, probe endpoints, connect, import or synchronise settings. Mask command arguments, env, headers, sensitive URLs and errors; never put secret-bearing config in model context or logs. Open source via normal editor/file policy. Existing Stop/disable actions apply only to host-owned runs/adapters where already supported.

:::warning[No new execution authority]

The normal application must not acquire the dev bridge feature, start an adapter, listen on a port, connect to a remote MCP server or execute repository configuration because this page exists. Inbound MCP execution, production outbound hosting, connection creation/credentials, arbitrary third-party tool calls and executable extensions remain separately gated (ADRs 0093/0112, P4-036). Show unsupported states rather than fake controls.

:::

## 6. Ownership, security and lifecycle

- ide-core owns discovery, source identity/revision, selection policy and read projections as a subsystem under ADR 0054. Reuse existing registry, workspace/path policy, invalidations and context pipeline. ide-ai remains filesystem/process independent, receives bounded authorised context and existing tool definitions. ide-workbench owns read models/navigation; native frontend renders/dispatches shared commands. Extend versioned contracts only where needed; frozen WebView stays buildable/tested, no new WebView UI.
- Opening manager or explicit selection acquires bounded discovery/read lease. Use existing workers for I/O and coalesced invalidations; publish generation-bound results only. Cancel/drop work on root/trust/selection change, last consumer close, AI disable, origin removal or shutdown. Keep active context pinned to reviewed revision; refuse further content on revocation. No watcher per skill, startup scan, timer polling, permanent parser worker, network or language-server launch.
- Management belongs to sorite.ai: unregister views/commands, reclaim owned catalogue/cache work on disable while retaining preferences. Re-enable lazily. Basic Markdown editing independent of AI. Hiding views does not stop active runs.
- Instructions and skills are untrusted contextual data with provenance, not host policy. Only explicit reviewed selection enters context with sharing and budget checks. Declared tools may narrow but cannot widen effective authority. No instruction changes model/provider settings, charter, approval, trust, permissions or execution policy. No automatic invocation, script execution, subagent delegation or background start.

## 7. Chosen files in agent runs {#agent-runs}

**Test builds only** until the owner turns it on ([amendment of ADR 0115](../../adr/0115-agent-skill-capability-management.md#agent-runs-amendment), [evidence](../../roadmap/agentic-workbench-validation.md#aw-015-built)).

```mermaid
sequenceDiagram
  actor Person
  participant Core as ide-core
  participant Run as Agent run (ide-ai)
  participant Model
  Person->>Core: Tick files, Send
  Core->>Core: Read, check sharing, replace secrets
  Core-->>Person: Review of the exact first request
  Person->>Core: Start Run (digest of that request)
  Core->>Core: Read again and compare
  Core->>Run: Snapshot of the approved texts
  loop Every request
    Run->>Core: May each file still be sent?
    Run->>Model: Request with the snapshot
  end
```

| Part | Where |
| --- | --- |
| Texts of a run, their frame and limits | `ide-ai`, `run_guidance.rs` |
| Requests, removing, replacing, pausing | `ide-ai`, `agent.rs` |
| Which file may go, the review, the digest it is approved by | `ide-core`, `guidance/for_runs.rs` |
| Start, record and "reviewed before" | `ide-core`, `ai_agent_runs.rs` |
| Picker, review and changed-file dialogs | `ide-workbench`, `model/run_files.rs`; `apps/desktop`, `run_files_ui.rs` |

- A start with files answers with a review and starts nothing. The second start carries the digest of the reviewed request, its address and its model. The files are read again for it, so a changed file gives another digest and another review.
- The block of files stands at the end of the user message, never in the system text, so the part of a request that is the same for every run stays the same.
- Tools, limits, charter and approvals are computed without the files.
- One place reads files into a run and one replaces them. Both use the rules of the context pipeline, and both refuse in product builds.

## 8. Delivery and evidence

Deliver native menu/navigation, discover/inspect/edit/validate scoped definitions and skills, reviewed Sorite AI context selection, actual capability explorer and host-known connection/exposure inspection. Opt-in user sources; supported bundled/installed data only. Creation templates, bulk import/export, automatic skill invocation, external-client synchronisation and production runtime integration are deferred. A necessary new manifest version/contribution needs normal separate review; otherwise show unsupported.

| Area | Required verification |
| --- | --- |
| Discovery | Actual repository skills, standard and incomplete metadata, client agents, nested instructions, duplicate names, multi-root, opted-in user source, edit/rename/delete, disabled extension and stale selection |
| Security | Malicious instructions/config, oversized or invalid metadata, alias/escape/path replacement, secret exclusions, denied trust/sharing, attempted tool widening; zero execution/network on inspect; no fabricated caller or approval |
| Capability parity | Compare registry, model/request projection and real dev adapter wire catalogue; change provider/extension, charter, trust, readiness and budget. No invocation on listing, no stale claims, unknown counters honest |
| Lifecycle | Hide/open/disable/re-enable, switch/root removal, cancel worker, revocation, late event, restart. No residual work/handle, implicit run start/stop or normal-build bridge |
| Native UI | Actual menu/palette, list/detail, filters, keyboard/focus, themes, unchanged existing layouts; real reproducible user guide screenshots |
| Performance | Matched startup AI off/on unopened, discovery/preview/filter, large malformed catalogue, hidden/closed/disabled idle, repeated lifecycle, context bytes, owner/UI latency and whole process-tree memory. Deterministic bounds/no-idle-work tests; advisory numeric results |

P4-040 verifies recovery/races, 041 security, 042 actual three-OS CI, 043 and AW-014 acceptance; AW-013/P4H-001/P4H-007 measure cost and lifecycle. Physical verification remains under ADR 0098/FINAL-000. Record Phase 4 ledger evidence, supported format matrix, proposed contract decisions and real screenshots when implemented. Preserve existing checkpoints and all production/runtime/model-run gates.
