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

Each server is started by the [process supervisor](./process-supervision.md), which owns its process tree, passes only a minimal environment and keeps the last 40 stderr lines (redacted) for crash reports. The client adds a writer thread (owns stdin) and a reader thread (owns stdout). Requests return immediately; responses and notifications are queued and delivered when the UI calls `poll`. The only blocking call is the bounded shutdown on exit.

Requests the server sends to the client are answered by the reader thread so the server never waits on the UI: `workspace/configuration` returns defaults, registration and progress requests are acknowledged, unknown methods get `MethodNotFound`.

## Protocol details

| Topic | Behaviour |
|---|---|
| Position encoding | UTF-16 (advertised explicitly; conversions in `ide-text`). |
| Document sync | Incremental when the server supports it, otherwise full text; `didSave` is sent so rust-analyzer runs `cargo check`. |
| Versions | Derived from the document revision; diagnostics for an older version are dropped. |
| Definition | `textDocument/definition`; `Location`, `Location[]` and `LocationLink[]` are accepted; the first result is opened. |
| Timeouts | Initialisation 60 s, requests 10 s (then `$/cancelRequest`). |
| Crashes | Reported with the first stderr line; restarted with backoff while documents need the server, up to 3 times unless it had run stably for 2 minutes. |
| Missing server | Reported once per workspace; syntax features keep working. |

## Testing without a real server

`ide-fake-lsp` is a deterministic server used by CI. It reports an error for every `ERROR` in a document (in UTF-16 columns, so multibyte text is exercised), resolves definitions of `fn name`/`function name`, exits on `CRASH_NOW`, can advertise full sync (`--full-sync`), start a child process (`--spawn-child`) and ignore shutdown (`--ignore-shutdown`) for process-tree tests. A real rust-analyzer test exists but is opt-in.
