---
title: LSP integration
---

# LSP integration

Language servers run as child processes speaking JSON-RPC over stdio. Message types come from `lsp-types`, framing from `lsp-server` (both maintained by the rust-analyzer project). The client itself is small and lives in `ide-languages::lsp`.

```mermaid
sequenceDiagram
  participant UI as UI thread (Ide)
  participant M as LanguageServiceManager
  participant T as transport threads
  participant S as server process
  UI->>M: open_document(rust file)
  M->>S: spawn, initialize
  S-->>T: initialize result
  T-->>M: event (waker requests repaint)
  UI->>M: poll()
  M->>S: initialized
  M-->>UI: Ready
  UI->>M: send_open(text)
  M->>S: didOpen
  S-->>T: publishDiagnostics
  UI->>M: poll()
  M-->>UI: Diagnostics(version)
```

## Threads and blocking

The server process is started on the connection thread, which then becomes the writer, so a slow start never blocks the UI; a missing binary is reported as a failed state through `poll` and not retried. Each server is started by the [process supervisor](./process-supervision.md), which owns its process tree, passes only a minimal environment and keeps the last 40 stderr lines (redacted) for crash reports. The client adds a writer thread (owns stdin) and a reader thread (owns stdout). Requests return immediately; responses and notifications are queued and delivered when the UI calls `poll`. The only blocking call is the bounded shutdown on exit.

Requests the server sends to the client are answered by the reader thread so the server never waits on the UI: `workspace/configuration` returns defaults, registration and progress requests are acknowledged, unknown methods get `MethodNotFound`.

## Protocol details

| Topic | Behaviour |
|---|---|
| Position encoding | Only UTF-16 is offered; a server that answers with another encoding is refused. Incoming positions are converted strictly and invalid ones dropped. |
| Document sync | Incremental when the server supports it, otherwise full text; `didSave` is sent so rust-analyzer runs `cargo check`. |
| Versions | Derived from the document revision; diagnostics for an older version are dropped; unversioned diagnostics are cleared on the next edit; near `i32::MAX` the document is reopened at 0. |
| Definition results | Carry the service generation; applied only if the [request ticket](./lifecycle.md#background-work-and-stale-results) still matches. |
| Definition | `textDocument/definition`; `Location`, `Location[]` and `LocationLink[]` are accepted; the first result is opened. |
| Timeouts | Initialisation 60 s, requests 10 s; an expired request is completed once and `$/cancelRequest` is sent. |
| Unknown responses | Responses with an unknown or already-expired ID are ignored. |
| Crashes | Reported with the first stderr line; restarted with backoff while documents need the server, up to 3 times unless it had run stably for 2 minutes. |
| Missing server | Reported once per workspace; syntax features keep working. |

## Protocol and resource limits

Every queue between a server and the UI is bounded, so a misbehaving server can slow only itself. Framing is done by `ide_process::framing` (shared with future debug adapters), which checks limits **before** allocating. Defaults live in `TransportLimits` and `ResourcePolicy`; tests use smaller values.

| Limit | Default | When exceeded |
|---|---|---|
| Header block | 4 KiB, 8 headers | Connection closed with a framing error |
| Message body | 32 MiB, one valid `Content-Length` | Connection closed with a framing error |
| Malformed frame (bad, duplicate or negative length, truncated body, invalid JSON) | n/a | Connection closed; crash handling restarts the server |
| Outbound queue | 1024 messages, 64 MiB | Document sync marked lost; server restarted and documents reopened from the current snapshot |
| Pending requests | 64 | New request refused with `Overloaded` |
| Events waiting for the UI | 1024 per server | Reader pauses (back-pressure on that server only) |
| Events handled per frame | 256, within 4 ms | Remainder handled next frame; a repaint is requested |
| stderr tail | 40 lines, bounded bytes per line | Older lines dropped |

```mermaid
flowchart LR
  S[Server stdout] -->|framing limits| R[Reader thread]
  R -->|bounded queue, blocks when full| Q[(Per-server events)]
  Q -->|round-robin, count and time budget| P[poll on UI thread]
  UI -->|bounded outbound queue| W[Writer thread] --> SI[Server stdin]
```

The manager polls servers round-robin, so a flooding server cannot starve another. Process control (stop, kill, exit status) goes through the [process supervisor](./process-supervision.md), not through these queues, so it still works when a queue is full. The connection-closed event is queued after earlier events, so ordering is kept.

:::warning[No silent edit loss]

If an edit cannot be queued, the client never skips it. It marks synchronisation lost, and the manager restarts that server with a new generation and reopens each document from its current text. Events from the old generation are discarded.

:::

These are functional safety bounds, not performance targets.

## Testing without a real server

`ide-fake-lsp` is a deterministic server used by CI. It reports an error for every `ERROR` in a document (in UTF-16 columns, so multibyte text is exercised), resolves definitions of `fn name`/`function name`, exits on `CRASH_NOW`, can advertise full sync (`--full-sync`), start a child process (`--spawn-child`) and ignore shutdown (`--ignore-shutdown`) for process-tree tests. For protocol tests it can misbehave after initialisation (`--after-init oversized|bad-json|bad-header|truncated|unknown|stop-reading|flood:N`), never answer definitions, and record what it receives (`--record`). A real rust-analyzer test exists but is opt-in.
