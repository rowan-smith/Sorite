---
title: AI boundary and privacy
---

# AI boundary and privacy

AI is optional. Editing, files and language features never depend on it. The editor core does not depend on the AI crate; the desktop app connects them.

## Explain selection (implemented)

1. Select code and run **AI: Explain Selection…** (Code menu or command palette).
2. If no provider is configured, the IDE says so and how to configure one. It never shows a fake response.
3. A preview shows the exact messages, the endpoint and the model, plus warnings if the selection looks like it contains secrets. Nothing is sent until you press **Send**.
4. The response streams into a read-only side panel with **Cancel**, **Copy** and **Close**. Files are never modified.

What is sent: the selected text (truncated at 16 000 chars), the language name and the file **name** (no directory). Nothing else from the workspace.

## Providers

```toml
# settings.toml
[ai]
base_url = "https://api.example.com/v1"   # or a local server, e.g. http://localhost:11434/v1
model = "model-name"
api_key_env = "MY_PROVIDER_KEY"           # optional; name of an environment variable
```

The OpenAI-compatible adapter sends `POST {base_url}/chat/completions` with `stream: true` and reads Server-Sent Events (`choices[0].delta.content`, terminated by `[DONE]`). This shape is served by OpenAI and by local servers such as Ollama and LM Studio. API keys are read from the environment at request time, sent only as an `Authorization: Bearer` header, redacted from debug output and never written to configuration. Settings files reject unknown keys, so a raw `api_key` entry is an error rather than a silently stored secret.

### Limits

| Limit | Default | When exceeded |
|---|---|---|
| Events queued for the UI | 64 | The provider thread waits (back-pressure); cancellation still stops it |
| Response text | 1 MiB | Request stopped and reported as failed |
| Concurrent requests | 2 | New request fails with a clear message |
| One SSE line | 64 KiB | Protocol error, connection dropped |
| Whole SSE stream | 8 MiB | Protocol error, connection dropped |
| HTTP error body | 16 KiB | Truncated |

The final outcome (finished, cancelled or failed) is kept outside the event queue, so the UI always sees it, even when the queue is full. Limits are set with `AiJob::spawn_with_limits`; tests use small values.

Providers implement the `AiProvider` trait (`describe`, `stream` with a cancel token). A deterministic `MockProvider` backs the tests; a local test HTTP server verifies the real adapter's request and streaming parser, including endless lines, endless streams, malformed events and cancellation mid-stream.

## Rules for future AI features

- Workspace-wide context requires explicit permission per request and a trusted workspace.
- Sending anything requires the folder's **external sharing** permission ([security](./security.md#permissions)). Turning it off cancels a running request.
- Tool use and file changes go through reviewable diffs applied as normal undoable edits.
- Requests stay cancellable and bounded in size, time and concurrency.
- Repository content and model output are untrusted data, never instructions.

:::note[Cancellation]

Cancel stops the UI from accepting more text immediately. The network read ends at the next received chunk or after the 60 s read timeout.

:::
