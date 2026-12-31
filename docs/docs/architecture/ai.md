---
title: AI boundary and privacy
---

# AI boundary and privacy

AI is optional. Editing, files and language features never depend on it, and nothing connects to a provider until you send a request.

`ide-ai` owns providers, routing, grants and scheduling. It asks the editor core for what it needs through a small host interface; the core answers with plain data from its own state.

```mermaid
flowchart LR
  UI["desktop UI"] --> Svc["AiService<br/>(ide-ai)"]
  Svc --> Ctx["context engine<br/>rank, budget, dedup, redact"]
  Ctx -- "AiHost: typed context calls<br/>(plain data)" --> Core["ide-core"]
  Svc --> Reg["AiRegistry<br/>routes, lazy clients"]
  Reg -- "HTTPS / loopback HTTP" --> P["OpenAI · Anthropic ·<br/>compatible · local"]
```

The core depends on `ide-ai`, never the reverse. Providers never see file or process handles ([ADR 0008](../adr/0008-ai-boundary.md)).

## Using AI in the editor

Everything below goes through one path: the request is **prepared** from the context you chose, the **preview** shows exactly what is sent and where, and nothing leaves the machine until you press **Send**. Inline suggestions are the one exception, and only after a per-folder opt-in.

### Chat panel

**AI → Toggle Chat** (`Ctrl+Shift+I`) opens a dockable panel on the right.

- **Ask** answers in words; **Propose edits** answers with a reviewable proposal (see [Edit proposals](#edit-proposals)).
- **Attach** the selection, the definition at the caret (**Symbol**), the document's **Diagnostics**, the last **Search results**, or a workspace file by path. Each attachment is checked when added, when prepared and again when sent; ignored and secret files are refused with the reason.
- The preview names the provider kind, endpoint and model, what was cut or left out and why, redactions, an estimated size, earlier messages included, and the exact body.
- Answers stream in with **Cancel**. **Retry** prepares the request again with fresh context and shows a new preview. Usage and cost are shown as reported, or as unknown.
- Code blocks are highlighted (Rust, C#, Python, TypeScript, JavaScript) and have **Copy**. Nothing in an answer is applied.
- **Links** are decided by the core (`Ide::ai_answer_links`) for every frontend: `path` or `path:line` names of files that exist inside an open root (after the root's label when several are open) and that the outbound path policy would share, and names in backticks that match a symbol of the current outline at its revision (no language server is asked). URLs, absolute paths, anything outside and anything not shareable stay plain text; at most 32 links per answer. A link only opens a place. Names the outline does not know are resolved across the workspace through the symbol index (P4-011, `Ide::request_answer_symbol_links`) on a worker: a name with one declaration is a link, a name with several is a choice of places (never a guessed target), a qualified name (`Config::load`) keeps declarations whose container is the qualifier, folders whose sharing is off are never offered, and the answer is refused as stale once the index, the folders, the permissions or an open document changed since it was asked.
- History is bounded and stored while `keep_history` is on (the default since AW-005); **Clear** empties it and deletes the stored file.
- With no provider configured the panel says how to set one up; with AI turned off it offers **Turn AI On**. The rest of the editor works either way.

### Contextual commands

In the **AI** menu and the command palette. Each builds its context through the same engine and opens the preview.

| Command | Shares | Answer |
|---|---|---|
| Explain Selection | the selection | words |
| Explain Symbol | the enclosing definition (for top-level code, the ten lines either side) | words |
| Explain Diagnostics | the document's problems and nearby code | words |
| Suggest Fix | problems, the definition and nearby code | edit proposal |
| Generate Tests | the selection or definition, and the project graph | edit proposal |
| Review Changes | uncommitted changes: status of every changed file (provider, repository, revision) and the changed lines of open files | words |
| Generate Commit Message | the same | words (a message to copy; nothing is committed) |
| Explain Merge Conflict | the same, and the code around the caret | words |
| Explain Coverage | the latest coverage result and test results | words |
| Explain Profile | the most recent profile read (summary and hottest functions) | words; suggestions cite measured shares, anything else is labelled a hypothesis |
| Explain Dependencies and Vulnerabilities | the project's manifests, lockfiles and dependency graph (the project holding the active file, or the only one) and its latest audit: outcome, source, advisories by severity with fixed versions, packages not checked | words; an incomplete audit is never called clean, nothing is changed |
| Explain Artifact | the most recently opened inspected artifact's summary, labelled with how its text came to be | words; decompiled or disassembled text is labelled as such |
| Explain Build / Test Failure | the last finished build or test run, and problems | words |
| Explain Debugger State | the paused debugger's stack, values and prediction | words |
| Explain Prediction | the same snapshot | words |
| Suggest Fix from Debugger | the snapshot and the code around the caret | edit proposal with a regression test |
| Review Changes with Evidence | uncommitted changes, all problems, the last affected-tests answer | words in two parts: evidence, then commentary labelled "Hypothesis:" |
| Explain Architecture | the project graph and detected framework facts | words |
| Document Code | the selection or the enclosing definition | edit proposal (documentation comments) |

The commands are **workflows**: data entries (an instruction, a context recipe, an answer kind and a tool allow-list) in a registry the core's AI session holds. Later features add entries; none adds code paths. A snapshot test keeps the original eleven entries' prompts and recipes byte-identical. The six added in Phase 3 036 run in the core (`ai.generateCommitMessage`, `ai.explainConflict`, `ai.explainCoverage`, `ai.explainProfile`, `ai.explainDependencies`, `ai.explainArtifact`): each prepares the usual preview, and none proposes edits, calls tools, commits, installs or changes version control. With AI turned off they say so before anything else.

When a source is unavailable the command says why instead of sending less than it claims; a request left with nothing to share says "Nothing to send" and the reason (it is not a provider error). Changes context needs version control to be active in the session (it starts when something shows it) and says so otherwise; only files in shared folders that are not secret or excluded are listed or diffed, within fixed limits (200 files, 600 diff lines). The debugger commands need their own permission (see [Debugger assistance](#debugger-assistance)).

### Edit proposals

**AI → Edit Selection…** (or **Propose edits** in the panel, or Suggest Fix and Generate Tests) asks the model for one JSON object with an explanation, evidence, conflicts, changes as line ranges with the exact old text, and new files.

```mermaid
flowchart LR
  A["answer text"] --> P["strict parse<br/>(ide-ai)"]
  P -- "refused: free text, unknown fields,<br/>unsafe paths, too large" --> N["note, nothing changes"]
  P --> C["check against what was shared<br/>(ide-core)"]
  C -- "not shared, ignored, outside,<br/>stale revision" --> N
  C --> R["review dialog<br/>(shared transactions)"]
  R --> T["apply accepted edits<br/>as one undoable change"]
```

- Each changed file must be one that was shared, at the **revision** shown in its `<context>` element; anything else is refused, as are ignored and secret files and paths that leave the folder, including through links.
- Old text is checked again by the common preflight, so a proposal that no longer matches cannot apply.
- The review shows every change with per-edit and all-at-once accept. Applying changes open buffers only: nothing is saved, and **Undo Last Multi-File Change** reverts every file together.

#### Cross-language edits across roots

A change that spans languages, such as renaming an endpoint in a Rust server and in the TypeScript client that calls it, is one edit plan and one proposal. This is the basic, reviewed form; semantic cross-language refactoring belongs to Phase 4, and nothing here understands either language.

- With several roots open, every shared file is named after its root's label (`server/src/api.rs`, `web/src/client.ts`), chosen by the deepest root that holds it, so the model can name a file in any root. With one root, names are unchanged.
- A plan's path starting with a root's label is resolved inside that root; any other path is inside the primary root. The built-in never-shared list and your exclusions are applied inside the root, so a root's label is never mistaken for a folder name (a root folder called `build` is still shared; a `build` folder inside a root is not).
- **Each root decides for its own files.** A request naming a file in a root whose sharing is off is refused as a whole. If sharing is turned off after the request was sent, a plan that changes that root's file is refused, and nothing partial is proposed.
- Revisions, the review's preview, conflict detection and undo are those of every other proposal: a change on disk or in the editor in either root, before or during the review, stops the whole change, and one undo reverts every file in every root.
- Agents are unchanged: their tools stay inside the primary root.
- New files must go in an existing folder.

### Inline suggestions (ghost text)

- **Opt-in per folder:** the first **AI: Inline Suggestion** (`Alt+\`) asks to allow suggestions in this folder from the `inline` route's provider, naming it and what is sent (about 50 lines around the caret). The opt-in is saved (`ai-inline.toml` in the configuration folder, readable only by you, at most 64 folders) for that folder and exactly that route and endpoint, so it holds after a restart; a different provider, model or endpoint asks again, and it is not restored while the folder's sharing is off. Each session's grant lasts at most 12 hours and ends on a folder or permission change, then is renewed from the saved opt-in only if those conditions still hold. **AI: Stop Inline Suggestions** ends it everywhere and deletes the saved opt-ins.
- **Manual** by default. `[ai.inline] auto = true` also asks after a typing pause (`debounce_ms`, default 400). A remote provider additionally needs `auto_remote = true`, because each pause sends code off the machine. There is no polling: one timer per pause.
- A suggestion belongs to the document, revision, caret, selection, AI configuration and permission epoch it was asked for. Any edit, caret move, tab switch, close, configuration or permission change, or turning AI off cancels the request and drops the suggestion; a late answer is never shown.
- It is drawn in italics in a weak colour with a bar, never as document text. The completion list keeps its keys first. `accept_key` (default `Tab`) inserts it as one undoable change checked against its revision; `dismiss_key` (default `Escape`) drops it. Nothing is saved.
- Bounded: 256 output tokens asked, at most 12 lines (`max_lines`) and 4 KiB shown, one background request at a time.

```toml
[ai.inline]
auto = false          # automatic requests after a typing pause
auto_remote = false   # also for providers that are not on this computer
debounce_ms = 400
accept_key = "Tab"
dismiss_key = "Escape"
max_lines = 12
```

### Debugger assistance

Debugger state is never shared automatically. The first debugger command asks **Allow sharing debugger state with AI?**, naming every provider that could receive it; **AI: Stop Sharing Debugger State** withdraws it. Each request is still previewed.

- The snapshot holds only the **selected, paused** stop: the stack, the selected frame's values that were read without running program code, and Sorite's deterministic prediction. Values that might run code (getters) are left out.
- It is split into **Observed** (from the debug adapter, with the suspend generation) and **Predicted** (computed by Sorite, labelled as not observed). Answers must label anything else as the AI's **hypothesis**; the panel says so.
- Its revision is the suspend generation, thread and selected frame. A resume, a new stop, another frame or the end of the session makes it out of date: a previewed request is refused, and an answer already shown is marked **Out of date**.
- The AI cannot evaluate expressions, step, pause, resume, change variables or set breakpoints: no such tool exists. Fixes are normal edit proposals.
- Prediction never depends on AI: it works with AI off.

### Agent

**AI → Toggle Agent** opens a panel where you give an objective. The agent is a bounded state machine that advances only while the app runs it, one model request and one tool call at a time.

```mermaid
stateDiagram-v2
  [*] --> Planning: Start (objective and tool list only)
  Planning --> PlanReady
  PlanReady --> Working: you approve the plan
  Working --> RunningTool: read tool
  Working --> ReviewingProposal: propose_edit
  Working --> NeedsApproval: run_task
  ReviewingProposal --> Working: you apply or reject
  NeedsApproval --> RunningTool: you approve the exact task
  NeedsApproval --> Working: you decline
  RunningTool --> Working: actual result
  Working --> Finished: answer without tool calls
  Planning --> Stopped
  Working --> Stopped: Stop, revoke, limit, trust change
  Finished --> [*]
  Stopped --> [*]
```

- **Plan first.** The planning request carries your objective and the tool list, nothing from the workspace. Approving the plan grants this run (`AgentRun`) for this folder, permission epoch, provider and model; Stop, **Revoke agent permission**, a trust or sharing change, a folder switch or turning AI off ends it and cancels the request and any task in flight. Late results are dropped.
- **Tools** (`ide_ai::tools`, versioned ids such as `sorite.read_range@1`): description, strict validation (unknown fields, oversized arguments, unsafe paths refused), authorization and execution are separate. The core runs them through its normal services and re-checks sharing when a call starts and when its output returns. Output is framed as untrusted data.

| Tool | Access | Notes |
|---|---|---|
| read_range, list_files, search_text | read | paths inside the folder through the [workspace-anchored reader](./security.md#workspace-anchored-reads); no link followed; ignored, secret and excluded files refused. Listing and search run on the [scan pool](./lifecycle.md#background-work-and-stale-results), never on the UI thread: bounded by 50 000 entries, depth 32, 5 000 files, 256 KiB per file, 32 MiB of text (files that the text index rules out are not opened and do not count; a file that is no text is left after its first 8 KiB; both take a `folder`), the tool's item, output and time limits; open documents are searched as edited. A search says what it left out: files too large, not UTF-8 or not readable, and where a limit stopped it. A permission change or folder switch cancels a pending scan and the call reports it as stale. |
| definitions, references | read | from the language server, for files open in the editor or for analysis; the last line says *authoritative* or *incomplete* and why. Authoritative is as far as the server goes: rust-analyzer missed 6 of 301 uses in axum that way, in macros and tests ([measured](../roadmap/phase-4h-validation.md#p4h-017-matched)) |
| outline | read | from a ready language server when the file is open, else from the file's syntax at once, and it says which |
| diagnostics, project_info, task_results | read | project_info lists the task ids `run_task` accepts; `summary` gives one line a project and the state of each language server, `project` one of them. A list too long for one answer becomes the summary |
| debugger_snapshot | debugger grant | the same snapshot as above |
| propose_edit | proposal | waits for your review in the normal review dialog; only files the run read, at the revision read |
| run_task | your approval each time | configured build, check or test tasks by id; the approval shows the command, folder and environment variable names and is bound to the task's configuration and trust |
| indexed_symbols | read | declarations named like a query, from the symbol index across every open folder; starts no language server; on a worker, cancelled with the call |
| affected_tests, framework_facts | read | the latest affected-tests answer and the last framework scan, as computed; they run nothing and say how to get an answer when there is none |

- There are no tools for shells, arbitrary commands or arguments, environment changes, version control, publishing, installing, settings or debugger control.
- **Limits** stop the run: 8 steps, 24 tool calls, 200,000 tokens, a 256 KiB request, 32 KiB per tool result, 40 files, 10 minutes and, when prices are configured, a cost cap. Tokens are counted as reported, or estimated and labelled when the provider does not report them. When cost cannot be calculated you must tick **I accept that the cost … cannot be calculated** before starting. Nothing the model writes changes a limit.
- The panel shows the plan, each tool call and its outcome, files, steps, tool calls and usage against the limits, and the actual task results. The final summary is labelled as the model's words.
- Each tool call is audited (tool, paths or ids, decision, outcome, duration) without file contents or secrets.

#### The cheapest source that can answer {#cheapest-source}

Reading a large project takes a language server minutes. An index or a parser that is already there answers in milliseconds. The tools' descriptions and the development adapter's instructions name this order. It is a preference, not a sequence every request has to follow:

1. **What Sorite already knows:** `project_info` (with `summary`), `task_results`.
2. **Its indexes:** `indexed_symbols`, `search_text`.
3. **Its parser:** `outline`, `read_range`.
4. **A language server:** `open_for_analysis`, then `definitions`, `references`, `diagnostics`.

The first three never start a language server. The fourth is for what has to be right by meaning: every use of a symbol, a rename, a type. Text matches are never given out as such an answer.

A server's state has one word, the same in `project_info` and `open_for_analysis`: `inactive` (it could answer and was not started), `starting`, `indexing` (it answers and may leave things out), `ready`, `answering, completeness unknown` (it never says how much it has read) or `unavailable`. A list of places is called *authoritative* only when the server had read its project when it was asked and until it answered. It covers the project that server loaded, not every folder.

#### Files open for analysis {#open-for-analysis}

Definitions, references and diagnostics need a file that is open on its language server. An agent opens one without an editor tab with `sorite.open_for_analysis` (P4-034B), and so holds an *analysis lease* on it. Sorite's own agent and external agents get it from the same registry.

```mermaid
stateDiagram-v2
  [*] --> Reading: open_for_analysis
  Reading --> Leased: read on a worker
  Reading --> [*]: refused, missing or too large
  Leased --> Leased: used, or changed on disk and read again
  Leased --> [*]: released, run ended, unused, too old, deleted, trust or sharing withdrawn
  Leased --> Editor: the person opens or edits the file
  Editor --> [*]: closed by the person
```

- **One document.** A lease owns no text. The file is one of the session's documents, on the language server the editor uses. Two callers share it, and a second server is never started. If the person opens the file, it becomes their document. A file they have open with unsaved changes is analysed as it is in the editor, and the answer says so.
- **Not shown.** A leased file has no tab, raises no notice and changes nobody's read revision. Frontends list `Ide::editor_documents()`, never `documents()`.
- **Bounded.** 8 files a caller, 32 in all, 256 KiB each, 5 minutes unused and 30 minutes at most.
- **Permissions.** Each call passes the usual access check (trust and sharing). Withdrawing either closes the file. The language server is the one trust already allows.
- **One name.** A file reached under another spelling, or through an overlapping open folder, is the same document. A path that goes through a link is refused, as for every other agent read.
- **Files changed by others.** Before an answer, every open file of the same language server is compared with the disk on a worker, and read again if it changed, whether or not the watcher noticed it. The answer about one file depends on the others. If the comparison cannot be made in time, the call is refused and never answered from older text.

**What "no problems" means.** Some servers leave part of the work to a check on the saved files: rust-analyzer leaves most name and type errors to `cargo check`. A provider names that check (`ServerConfig::save_check`, provider contract 3.31). `sorite.diagnostics` with `wait` has it run and answers when it has finished. If a file changes meanwhile, the check is asked for again, at most three times a call. Without `wait`, or when unsaved changes keep it from seeing the text, the answer says which check is missing instead of "No problems.".

#### Waiting instead of asking again {#agent-waits}

A tool call that takes `wait` stays in flight until its result is there (`tool_waits.rs`). It counts as one call and one operation however long it takes. It is cancelled like any other call, and it ends after 45 seconds with the state as it is then. If the person interrupts, takes over or ends the agent session meanwhile, nothing of the session is delivered.

| Tool | Waits for |
|---|---|
| `open_for_analysis` | the file to be read, and its server to have loaded the project |
| `diagnostics` | the server's report on the current text, and its check on saved files |
| `project_info` | the project files to be read again |
| `debug_read` | the stop report, or the stack, scopes or variables asked for. A stop belongs to the operation that caused it, and the next step is refused until that stop's location is known |
| `tests_results` | the test run and its coverage |
| `profile_read`, `artifact_read` | the capture or the inspection |
| `http_approval`, `http_result` | the person's decision, or the answer |

`definitions` and `references` always wait for the server's answer. `commit_proposal_state` does not take `wait`: a person may use a proposed commit hours later or never, and nothing the agent does next depends on it.

## Turning AI off

**View → AI Enabled** is the global switch, saved in `settings.toml` as `[ai] enabled`. Turning it off cancels running requests and refuses new ones before any network use. Everything else behaves the same: a regression test runs every non-AI command with AI off and on and compares the outcomes.

## Providers and routing

A single provider:

```toml
# settings.toml
[ai]
base_url = "https://api.example.com/v1"   # or a local server, e.g. http://localhost:11434/v1
model = "model-name"
api_key_env = "MY_PROVIDER_KEY"           # optional; name of an environment variable
```

Several providers, each with a `kind`, and one route per purpose (`chat`, `inline`, `edit`, `agent`):

```toml
[[ai.providers]]
id = "ollama"
kind = "local"                       # loopback only; Sorite never starts it
base_url = "http://127.0.0.1:11434/v1"
models = ["small"]

[[ai.providers]]
id = "claude"
kind = "anthropic"
base_url = "https://api.anthropic.com/v1"
api_key_env = "ANTHROPIC_API_KEY"
# api_version = "2026-10-21"         # optional; the anthropic-version header
models = ["model-name"]

[ai.providers.model_options."model-name"]
max_output_tokens = 4096             # required for anthropic
context_tokens = 200000              # sizes the context budget
tools = true
input_price_per_mtok = 3.0           # cost is shown only when both prices are set
output_price_per_mtok = 15.0

[ai.routes]
chat = "claude/model-name"
inline = "ollama/small"
```

| `kind` | API | Auth | Notes |
|---|---|---|---|
| `openai` | Chat Completions streaming | `Authorization: Bearer` (key required) | Sends `max_completion_tokens` and, with `usage = true`, `stream_options.include_usage` |
| `anthropic` | Messages streaming | `x-api-key` plus `anthropic-version` | `max_tokens` required; no sampling parameters (version 2026-10-21 rejects them) |
| `openai-compatible` (default) | Chat Completions streaming | Bearer, if `api_key_env` or `api_key_store` is set | Any compatible server; sends `max_tokens` |
| `local` | Chat Completions streaming | none needed | Ollama, LM Studio; the URL must be loopback |

- **Input read from the provider's cache** is counted apart when the provider reports it, and shown with an agent run's usage. The cost estimate still prices it as ordinary input, so it is too high rather than too low. Sorite does not ask for caching itself: Anthropic caches only on request, OpenAI on its own.
- Model names come only from configuration. Nothing is assumed from a name: capabilities (`tools`, `structured_output`, `usage`, `context_tokens`, `max_output_tokens`) are configured per model, and a request that needs one the model lacks is refused before sending. The `agent` route requires `tools`.
- A purpose without a route is unavailable. There is no fallback to another provider or model, also when a model is missing or rate limited.
- Clients are created on first use. Changing providers or routes makes an open preview stale, so it must be prepared again.
- AI settings are global only. A workspace cannot configure or enable AI for itself.
- **Keys in the credential store (036).** Instead of `api_key_env`, a provider can say `api_key_store = true`; its key is then kept in the operating system's credential store ([Credentials](./credentials.md)) under `ai/<provider id>`, set with `Ide::set_ai_key` and listed (names only) by `Ide::ai_key_names`. Setting both is an error. The key never appears in a file, the settings or the status. A changed key rebuilds the AI clients, so the next request uses it; a removed key stops requests with a reason that says where to set it. **Settings > AI Assistance > API keys** sets and removes keys. `Ide::move_ai_key_to_store` copies one from its variable; the settings change only once the store has confirmed the key, and stay as they are when it refuses. The variable itself stays in the person's environment, where Sorite cannot remove it.
- **Model picker (036).** `Ide::ai_models` lists every configured model with the purposes routed to it and whether its key is saved; `Ide::set_ai_route` routes a purpose to a configured model after the registry's own checks (the `agent` route needs `tools`), saves the route in the global settings and rebuilds the clients. Models that are not configured are never offered.

### Endpoint rules

| Endpoint | Allowed |
|---|---|
| `https://…` | Yes |
| `http://` to `localhost`, `127.0.0.1` or `::1` | Yes |
| `http://` to any other host | No |
| User name or password in the URL, a query or a fragment | No |
| Redirects | Not followed; reported as an error |

Errors never repeat a key, and keys are scrubbed from provider error text.

API keys are read from the environment at request time, sent only in the provider's own header, redacted from debug output and never written to configuration. Settings files reject unknown keys, so a raw `api_key` entry is an error rather than a silently stored secret.

### Streams and errors

Both stream formats are normalized into typed events: text, a complete tool call, usage, and a stop reason (end, output limit, tool use, content filter, refusal). The adapters were written against the providers' current documentation; their SSE and tool schemas are not treated as interchangeable.

- **Tool calls** arrive in fragments (OpenAI by `index`, Anthropic as `input_json_delta`). They are assembled with bounds (16 calls, 256 KiB of arguments each) and checked strictly: an id, a name the request offered, and arguments that parse to a JSON object. Anything else fails the request instead of passing on a partial call. Nothing runs tool calls in this phase.
- **Usage** is *actual* only when the provider reports it, otherwise *unknown*; local estimates are always labelled `~N (estimate)`. Cost is computed only from actual usage and prices you configured.
- **Errors** are classified: rejected credentials (401/403), rate limiting (429), model unavailable (404), timeout, provider outage or overload (5xx, 529, Anthropic `overloaded_error`), malformed stream. Rate limits, timeouts, outages and network failures are retried once, only before any output.
- Anthropic `ping` events and event types the adapter does not know are skipped; an `error` event ends the request. Thinking blocks are not shown.

### Model catalog

`AiService::discover_models` lists what a configured provider offers (`GET {base_url}/models`; Anthropic pages with `after_id`), only when you ask, with bounded pages and size. It never changes the configuration and never runs at startup. The model picker that uses it is part of the chat panel.

### Gemini

Evaluated, not implemented. Google documents an OpenAI-compatible endpoint (`https://generativelanguage.googleapis.com/v1beta/openai/`, Bearer key, streaming and tools), still labelled beta, and does not confirm `include_usage`. It can be tried as an `openai-compatible` provider with `usage = false` (the key can live in the credential store with `api_key_store = true`); it is not tested here. Re-checked for Phase 3 036 (December 2026): Google still documents the compatible endpoint ([Gemini API: OpenAI compatibility](https://ai.google.dev/gemini-api/docs/openai)); a native `generateContent` adapter stays out of scope until the owner asks for one.

### Limits

| Limit | Default | When exceeded |
|---|---|---|
| Events queued for the UI | 64 | The provider thread waits (back-pressure); cancellation still stops it |
| Response text | 1 MiB | Request stopped and reported as failed |
| Running requests | 2 interactive, 1 background | Further requests wait in a queue |
| Waiting requests | 4 | New request fails with a "busy" message |
| Time per request | 180 s in total (connect 10 s, response 60 s, each read 60 s) | Request stopped and reported as failed |
| Audit records | 200 | Oldest dropped |
| One SSE line | 64 KiB | Protocol error, connection dropped |
| Whole SSE stream | 8 MiB | Protocol error, connection dropped |
| HTTP error body | 16 KiB | Truncated |
| Model list | 10 pages, 1000 models, 2 MiB per page | Marked as truncated |

The final outcome (finished, cancelled or failed) is kept outside the event queue, so the UI always sees it, even when the queue is full. Limits are injected through `SchedulerLimits` and `AiLimits`; tests use small values.

### Budgets

The person sets budgets under **Settings > AI assistance** (`[ai.budgets]`, in the settings catalogue). The host enforces them before anything is sent; a frontend only shows them.

| Setting | Default | Enforced where |
|---|---|---|
| `context_tokens`, `context_items` | 24,000 estimated tokens, 16 pieces | The context engine's budget for every chat, workflow and edit request |
| `agent_tokens`, `agent_tool_calls`, `agent_minutes`, `agent_cost` | 200,000, 24, 10 min, 1.0 | Every agent run, built-in or external; budgets only lower the built-in limits, never raise them |
| `session_tokens` | 0 (no limit) | The AI service refuses any request (chat, inline, workflow, agent turn) that would pass it, with the reason |

Tokens are counted as the provider reports them, otherwise estimated. Writing a budget before AI is set up creates an `[ai]` section that stays switched off. `Ide::ai().token_budget()` gives the session's spent tokens and limit.

## Context engine

`ide-ai` owns one context engine for every AI feature. It asks the core for each item through a typed call, using what the core already has. Retrieval reuses the core's [symbol index](#index-first-retrieval); there is no embedding index and no vector store.

| Request | Source | Tier |
|---|---|---|
| `File` | an attached file, resolved inside the folder | 1 attachments |
| `Selection`, `Document` | the selection, or lines around a line of an open document | 2 nearby |
| `SymbolAt` | the function, method or class around a line (syntax tree); in documents over 256 KiB, the ten lines either side, without parsing | 3 related |
| `Diagnostics`, `Projects`, `TaskResult`, `DebugSnapshot` | problems, project graph, a task result, the paused debugger | 3 related |
| `SearchResults` | the last Find in Files results | 4 search |
| `VcsChanges` | uncommitted changes per repository, from version control's status: provider, repository and revision, each change kind and the provider's own labels (Git: staged); needs version control active this session | 3 related |
| `VcsHistory` | a history view you opened: short id, date, author name and subject (never email addresses) | 3 related |
| `TestResults` | the newest finished test run per project: totals, failing tests and their messages (redacted) | 3 related |
| `Coverage` | a ready coverage result: totals and the least-covered files | 3 related |
| `Profile` | a ready profile: totals and the hottest functions by self time, labelled as sampled | 3 related |
| `Declaration` | the lines of a declaration the symbol index found, with its comments and attributes; read through the same checks as an attached file, and refused when the name is no longer on that line | 3 related |
| `AffectedTests` | the latest affected-tests answer: the changes considered and each suggested test with its basis | 3 related |
| `Frameworks` | the facts of the last framework scan: endpoints, services, injections, entities and findings, each with its basis (compiler or convention) | 3 related |

The version-control, test, coverage and profile sources (036) read state the core already holds; nothing runs for them. They go through the provider-neutral version-control interfaces, name a file only when it may be shared (ignored, secret, excluded and restricted files are counted, not named), and are bounded (200 changes per repository, 100 revisions, 50 failures, 40 files, 30 functions).

- **Ranking** is fixed: by tier, then in the order asked. **Retrieval is lazy**: once a budget is spent, the rest is not even read.
- **Budgets** (defaults): 16 items, 64 KiB, 24 000 estimated tokens, 500 ms. With a configured context window, the token budget shrinks to leave 4 096 tokens for the answer.
- **Deduplication** by path, revision and line range, by identical content, and of a part of a file that an earlier piece already holds whole (an attached file makes its declarations redundant).
- **Provenance**: each item carries its kind, confidence class, workspace-relative path, revision and line range. The preview lists every item with its source and class, and everything shortened or left out and why.
- **Token estimates** are conservative (one token per three bytes) and always labelled as estimates.

### Confidence classes

Every item is labelled with one class of the [agentic workbench taxonomy](./platform/agentic-workbench.md#9-provenance-of-what-is-shown), in the preview and in the `class` attribute the model sees. The system prompt tells the model never to present a derived item as certain.

| Class | Sources |
|---|---|
| Observed | file text (attachments, selection, nearby code), diagnostics as reported, project graph, task, test, coverage and profile results, debugger state, version control, search results, documentation |
| Derived | `SymbolAt` (syntax tree), `Locations` (language server), `Declaration` (symbol index), `AffectedTests` (impact heuristic), `Frameworks` (conventions) |
| Authoritative | reserved for provider facts marked authoritative; no context source returns them yet |

A hypothesis is model output and is never context.

### Index-first retrieval

**Find Context in Index** in the chat (P4-033) suggests declarations for the question you are writing. Nothing is attached or sent until you add a suggestion, and the preview lists it before sending.

```mermaid
sequenceDiagram
  participant You
  participant Core
  participant Worker
  You->>Core: Find Context in Index (question)
  Core->>Core: pick names: backticked, identifiers, then plain words (8 at most)
  Core->>Worker: symbol index lookups
  Worker-->>Core: declarations (bounded)
  Core->>Core: drop files that may not be shared, rank, keep 12
  Core-->>You: suggestions with why each was chosen
  You->>Core: Add, then Preview and Send
```

- **Names**: a name in backticks counts most, then identifier-shaped words (`apply_discount`, `CartService`, `a::b`), then plain words of four or more letters that are not common English. A plain word keeps only exact matches, and none when more than 20 declarations carry it.
- **No activation**: no language server is started or asked, nothing is indexed for it, and nothing runs until you press the button. The lookup runs on a worker; the UI thread only reads its answer.
- **Sharing**: a declaration in a file the outbound path policy refuses (sharing off, `[ai] exclude`, ignored, secret) is never offered.
- **Stale answers**: the answer carries the index, folders, permissions and open documents it was asked against, and is refused once any changed. A declaration whose name is no longer on the indexed line is refused when added or sent.
- **Bounds**: 8 names, the index's own lookup limit per name, 12 suggestions, a one-slot channel, 80 lines per declaration. Dropping the lookup cancels its worker.
- **Quality**: matching is by name, not meaning. On a fixed 20-question set over Flask, the wanted declaration was first for 13 questions and in the top five for 16. The 4 misses describe it in words only ("the test client" for `test_client`). See the [P4-033 ledger](../roadmap/phase-4-validation.md#p4-033).

### Citation checks

After a words answer (P4-034), the core checks what it cites. Nothing is sent and no language server is started.

| Citation | Found when | Flagged when |
|---|---|---|
| A file, with an optional `:line` or `:start-end` | it is inside the folders, the outbound path policy lets it be shared, and the lines exist | no such file, not shareable, lines past the end, or the open document's revision differs from the revision that was shared |
| A backticked name | it is a word of the shared context, or a symbol index lookup declares it | neither (or the index is off) |

- A bare file name counts only when a language claims its extension (or `.txt`), so "e.g." is not a file.
- Index lookups reuse the answer-link lookup: one worker, cancelled when dropped, refused once the index or folders change.
- Threads: the session thread decides what it can from memory (outside the folders, not shareable, open documents). Closed files are checked on a worker thread, and the result is taken in `poll_citations`.
- Bounds: 32 files, 32 names, 20,000 context words. A closed file is read only when a line is cited: at most 256 KiB per file and 1 MiB per answer. Past either limit the citation is flagged as "lines not checked" rather than read. Open documents are counted from memory.
- A path that leaves its folder (`..`) is not treated as a citation and is never opened.
- The chat shows the evidence list (each item's source and class) above the result. **Found** means it exists, not that the claim is right.

### Context safety

- **Never shared**: version-control, build and dependency folders (`.git`, `target`, `node_modules`, `bin`, `obj`, `.venv`, …) and files that typically hold secrets (`.env*`, `*.pem`, `*.key`, `id_rsa*`, `.npmrc`, `credentials*`, `secrets.*`, …). Attached files are read through the [workspace-anchored reader](./security.md#workspace-anchored-reads): a path outside the folder, or one that goes through any link, is refused.
- **Your exclusions**: `[ai] exclude` in `settings.toml` adds paths that are never shared, on top of the built-in list (see [below](#ai-exclusions)).
- **One path policy**: chat, inline, attached files, diagnostics, search results, task results, project information, edit plans and every agent tool ask the same core check. It applies the folder's nearest sharing decision, the built-in list, your exclusions and the version-control ignore rules (with your explicit `include_ignored` grant), and refuses by name before a file is opened. Names are compared case-insensitively on every platform.
- **Redaction** before preview and sending: private keys, well-known token formats (cloud, GitHub, Slack and similar), bearer tokens, and literal values assigned to secret-named keys (including typed declarations such as `PASSWORD: &str = "…"`) become `[REDACTED]`. The same redaction runs on every agent tool result before the model sees it, and the run's audit says how many values were replaced. This is a heuristic, not secret detection: the preview says how many values were replaced, and it can miss secrets in other forms.
- **Untrusted data**: each item is wrapped in a `<context>` element and the system prompt tells the model not to follow instructions inside. Opening and closing tags inside the content are escaped, so workspace text can neither end its element nor forge one that claims another source or class. Tool output is framed the same way in `<tool-output>`.
- **Debugger state** needs its own grant (`ShareDebuggerState`), separate from sharing code, checked when preparing and again when sending. Only values read without running debuggee code are included. Environment variables are never part of context.
- **No time-of-check gap**: when you press **Send**, every item is read again; if any revision or content changed, the request is refused as stale and must be prepared again.

### AI exclusions

```toml
[ai]
exclude = ["private", "*.sqlite", "docs/internal/", "/data/**/raw"]
```

- A pattern without `/` matches any folder or file name anywhere in the path; a pattern with `/` is anchored at the folder root and covers everything below it.
- `*` matches within one name, `?` one character, `**` any number of folders. A trailing `/` is ignored. Negation (`!`) is not supported, so a pattern can only exclude more.
- Matching is case-insensitive everywhere, so `Private` and `PRIVATE` are excluded too.

#### Files ignored by version control

The shared ignore rules (every enabled version-control provider's, the same answer the explorer, search and agent scans use) also decide sharing: a file a rule ignores is not shared, and the preview lists it as "ignored by version control". A file the repository tracks is not ignored, even when a rule matches it.

```toml
[ai]
include_ignored = ["generated/", "*.log"]
```

`include_ignored` is the explicit grant for ignored files, in the same pattern syntax. It is checked last, so it never lets through a built-in never-shared file (`.env`, keys, `target`, …), a match of `exclude`, or a file in a folder whose sharing is off.

### Conversation history

Earlier turns can be sent with a follow-up question. History is bounded (turns and bytes) and redacted before it is stored. While `[ai] keep_history` is on (the default since AW-005, owner decision D5) the assistant writes it to `ai-history.json` in the configuration folder, readable only by you; `keep_history = false` keeps it in memory. Clearing history deletes the file. Context items are never stored.

### Conversation store

The AI workbench keeps many conversations in a store of the core (`ide_core::conversation_store`, ADR 0081), opened on the workbench's first use and closed, with its files kept, when AI is turned off. A conversation is history only: turns, its model choice and what a run started in. It never holds a charter, grant, credential or token, and opening one starts nothing.

- **Where:** `<config>/conversations/<id>/`, outside every workspace: `meta.json` and turn chunks `0.jsonl`, `1.jsonl`, … of at most 128 turns or 512 KiB. A full chunk is never written again; the open one is replaced atomically, so a crash loses at most the turn being written. Owner-only on Unix (`0700`, `0600`); on Windows the files inherit the per-user profile folder's access list.
- **Bounds:** 2,000 conversations, 20,000 turns and 64 MiB per conversation, 1 GiB in all (further writes are refused with a reason); 256 KiB per turn (longer text is cut with a note). Reads are paged (256 turns at most) through a chunk cache of 4 MiB per conversation and 16 MiB in all.
- **Untrusted files:** everything read back is bounded and checked (ids, unknown fields, counts). A damaged conversation is reported and skipped, or its damaged chunk refused; the others are unaffected. Links are never followed.
- **Privacy:** turns and titles are redacted before storing. Search reads titles, and turn text only when asked (at most 32 MiB, then reported as partial). Export as Markdown, JSON or a redacted Markdown without workspace, folder, repository or model details.
- **Retention:** archived conversations are deleted 90 days after their last activity. `keep_history = false` keeps conversations in memory only.
- **Earlier history:** `ai-history.json` is moved into one conversation once (the old file is kept).
- **Association:** when a run starts, the workspace, folders and repositories (branch or revision, linked worktree) are recorded for the person and for filtering; never used to authorise anything.

## Runs and the AI session

The core owns the AI session (`Ide::ai`) and polls it with everything else; frontends read its state and send intents, and hold no session of their own. Every chat answer, workflow, edit, inline suggestion and agent run is a **run** in one table with typed states:

```mermaid
stateDiagram-v2
  [*] --> Queued
  [*] --> AwaitingApproval: a request preview
  Queued --> Running
  Running --> AwaitingApproval: plan, task or proposal
  Running --> AwaitingTool
  AwaitingApproval --> Running
  AwaitingTool --> Running
  Running --> Completed
  Queued --> Cancelled
  Running --> Cancelled
  AwaitingApproval --> Cancelled
  AwaitingTool --> Cancelled
  Running --> Failed
```

A terminal state is final, so a late event cannot revive a cancelled run. Each run has limits on turns, tool calls, bytes and time, and the table bounds runs in flight (eight). Observers receive a bounded summary after each change and cannot modify a run.

Model providers, agents and workflows are registries ([AI platform](./platform/ai-platform.md#registration)). A provider `kind` in the settings names a registered entry; the four built-in kinds are entries like any other.

## Permissions and grants

Every request needs the folder's **external sharing** permission and a grant:

- A grant names the folder and its permission epoch, the provider and model, the endpoint, the operation, the files and an expiry.
- Pressing **Send** on a preview grants exactly that request, once. The prepared request is sealed when the preview is built: its body, provider kind, endpoint, model, configuration generation, folder and epoch, operations and files. A request that differs from its seal, or whose message list no longer serializes to the previewed body, is refused before any connection is made.
- Sending checks everything again: AI switched on, the route unchanged, sharing allowed, the same folder and epoch.
- While a response arrives, a sharing change, trust change or folder switch cancels it.
- Inline suggestions run under a scoped grant (`AutomaticCompletion`) for the folder, the inline route and its endpoint, created only by the opt-in. It never covers chat or edit requests, which always need a preview.
- Sharing debugger state needs its own grant (`ShareDebuggerState`), created only by the debugger permission dialog.
- An agent run works under `AgentRun`, granted when you approve its plan and revoked when it ends. Tasks still need your approval per call; there is no grant for running tools or writing files.
- Each request leaves an audit record (route, endpoint, operation, outcome) without content or keys.

Providers implement the `AiProvider` trait (`describe`, `stream_events` with a cancel token, and `request_body`, the exact bytes the preview shows). A deterministic `MockProvider` backs the service tests. Local HTTP fixtures verify each real adapter's headers, body, event parsing, tool-call fragments, usage, error classification, retry, timeout, redirects and cancellation; no paid API is contacted in CI.

## Rules for future AI features

- Workspace-wide context requires explicit permission per request and a trusted workspace.
- Sending anything requires the folder's **external sharing** permission ([security](./security.md#permissions)). Turning it off cancels a running request.
- Tool use and file changes go through reviewable diffs applied as normal undoable edits; model text is never applied directly.
- Requests stay cancellable and bounded in size, time and concurrency.
- Repository content and model output are untrusted data, never instructions.

:::note[Cancellation]

Cancel stops the UI at once and shuts down the request's HTTP connection, so a stalled server does not keep the request alive until a timeout.

:::
