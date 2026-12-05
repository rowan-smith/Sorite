---
title: AI boundary and privacy
---

# AI boundary and privacy

AI is optional. Editing, files and language features never depend on it, and nothing connects to a provider until you send a request.

`ide-ai` owns providers, routing, grants and scheduling. It asks the editor core for what it needs through a small host interface; the core answers with plain data from its own state.

```mermaid
flowchart LR
  UI["desktop UI"] --> Svc["AiService<br/>(ide-ai)"]
  Svc -- "AiHost: scope, sharing,<br/>selection as data" --> Core["ide-core"]
  Svc --> Reg["AiRegistry<br/>routes, lazy clients"]
  Reg -- "HTTPS / loopback HTTP" --> P["provider"]
```

The core depends on `ide-ai`, never the reverse. Providers never see file or process handles ([ADR 0008](../adr/0008-ai-boundary.md)).

## Explain selection (implemented)

1. Select code and run **AI: Explain Selection…** (Code menu or command palette).
2. If no provider is configured, the IDE says so and how to configure one. It never shows a fake response.
3. A preview shows the exact messages, the endpoint and the model, plus warnings if the selection looks like it contains secrets. Nothing is sent until you press **Send**.
4. The response streams into a read-only side panel with **Cancel**, **Copy** and **Close**. Files are never modified.

What is sent: the selected text (truncated at 16 000 chars), the language name and the file **name** (no directory). Nothing else from the workspace.

## Turning AI off

**View → AI Enabled** is the global switch, saved in `settings.toml` as `[ai] enabled`. Turning it off cancels running requests and refuses new ones before any network use.

## Providers and routing

A single provider:

```toml
# settings.toml
[ai]
base_url = "https://api.example.com/v1"   # or a local server, e.g. http://localhost:11434/v1
model = "model-name"
api_key_env = "MY_PROVIDER_KEY"           # optional; name of an environment variable
```

Several providers, with one route per purpose (`chat`, `inline`, `edit`, `agent`):

```toml
[[ai.providers]]
id = "local"
base_url = "http://127.0.0.1:11434/v1"
models = ["small"]

[[ai.providers]]
id = "hosted"
base_url = "https://api.example.com/v1"
api_key_env = "EXAMPLE_KEY"
models = ["pro"]

[ai.routes]
chat = "hosted/pro"
inline = "local/small"
```

- A purpose without a route is unavailable. There is no fallback to another provider.
- Clients are created on first use. Changing providers or routes makes an open preview stale, so it must be prepared again.
- AI settings are global only. A workspace cannot configure or enable AI for itself.

### Endpoint rules

| Endpoint | Allowed |
|---|---|
| `https://…` | Yes |
| `http://` to `localhost`, `127.0.0.1` or `::1` | Yes |
| `http://` to any other host | No |
| User name or password in the URL, a query or a fragment | No |
| Redirects | Not followed; reported as an error |

Errors never repeat a key, and keys are scrubbed from provider error text.

The OpenAI-compatible adapter sends `POST {base_url}/chat/completions` with `stream: true` and reads Server-Sent Events (`choices[0].delta.content`, terminated by `[DONE]`). This shape is served by OpenAI and by local servers such as Ollama and LM Studio. API keys are read from the environment at request time, sent only as an `Authorization: Bearer` header, redacted from debug output and never written to configuration. Settings files reject unknown keys, so a raw `api_key` entry is an error rather than a silently stored secret.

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

The final outcome (finished, cancelled or failed) is kept outside the event queue, so the UI always sees it, even when the queue is full. A failed network call or an HTTP 429/5xx is retried once after a short pause, but only if no text was shown yet. Limits are injected through `SchedulerLimits` and `AiLimits`; tests use small values.

## Permissions and grants

Every request needs the folder's **external sharing** permission and a grant:

- A grant names the folder and its permission epoch, the provider and model, the endpoint, the operation, the files and an expiry.
- Pressing **Send** on a preview grants exactly that request, once.
- Sending checks everything again: AI switched on, the route unchanged, sharing allowed, the same folder and epoch.
- While a response arrives, a sharing change, trust change or folder switch cancels it.
- Sharing debugger state, running tools and writing files cannot be granted yet.
- Each request leaves an audit record (route, endpoint, operation, outcome) without content or keys.

Providers implement the `AiProvider` trait (`describe`, `stream` with a cancel token). A deterministic `MockProvider` backs the tests; a local test HTTP server verifies the real adapter's request and streaming parser, including endless lines, endless streams, malformed events and cancellation mid-stream.

## Rules for future AI features

- Workspace-wide context requires explicit permission per request and a trusted workspace.
- Sending anything requires the folder's **external sharing** permission ([security](./security.md#permissions)). Turning it off cancels a running request.
- Tool use and file changes go through reviewable diffs applied as normal undoable edits.
- Requests stay cancellable and bounded in size, time and concurrency.
- Repository content and model output are untrusted data, never instructions.

:::note[Cancellation]

Cancel stops the UI at once and shuts down the request's HTTP connection, so a stalled server does not keep the request alive until a timeout.

:::
