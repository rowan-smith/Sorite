---
title: Lazy loading and resources
---

# Lazy loading and resource management

Nothing heavy starts until a user action needs it, and nothing stays alive longer than a documented policy allows.

## At the start {#start}

A start without a folder opens no store, starts no program and has four kinds of threads, all asleep: reading and saving files, listing folders, highlighting, and the structure of data files. A test counts this (`idle_start.rs`).

Two things are read while the window opens, because the first picture needs both: the fonts of the machine, and the descriptions of the bundled extensions. Each is read once for the process ([measurements](../roadmap/phase-4h-validation.md#p4h-004-start)).

## Language services

```mermaid
stateDiagram-v2
  [*] --> Starting: first permitted document opens
  Starting --> Running: initialized
  Starting --> Failed: cannot start
  Running --> Stopping: idle grace elapsed
  Stopping --> [*]
  Running --> Crashed: unexpected exit
  Crashed --> Starting: backoff, still needed
  Crashed --> Failed: restarts used up
  Failed --> Starting: user restarts
```

A service is shared by every compatible document while it runs; "idle" means it has no documents. Failure to start covers a missing binary, an initialisation error and a server that does not finish initialising in time.

**How long a server may take to start.** 60 s. After that it may go on for as long as it is at work, up to 300 s: its process tree used at least 1 % of a processor since the last look, or it wrote something. The status bar then says "still starting". A server that hangs is given up after 60 s and one more look (at most 15 s). Editing never waits for a server (`editing_goes_on_while_a_server_starts`).

1. Opening a folder starts no language server.
2. Opening a document reads it on a background thread, identifies its language and hands it to the syntax worker; highlighting appears when the first parse finishes.
3. A server starts only for a trusted folder, a file inside it, and a server the profile allows.
4. One service runs per *(workspace root, server id)*; every compatible document shares it. Ten Rust tabs use one rust-analyzer.
5. A TypeScript document cannot start rust-analyzer; different languages use different services.
6. When a service has no documents, it keeps running for the profile's `idle_grace_seconds` (30 s generic, 300 s rust) so quick close/reopen does not restart it. Then it receives `shutdown`/`exit`.
7. `max_running_services` is a hard cap. When it is reached, the longest-idle *eligible* service is stopped first: one with no open documents and no outstanding requests (a request in flight holds a lease). If none is eligible, the new service is refused with a notice that says which limit was hit.
8. Stopping (idle eviction, trust revocation, workspace switch, profile) sends `shutdown`/`exit`, then kills the server's whole process tree after the shutdown timeout. A stopped or untrusted service is never restarted automatically; a workspace switch does not wait for old servers.
8. Text buffers belong to the core. Stopping, crashing or restarting a service never touches unsaved text; on restart, open documents are re-sent with their current contents.

9. **Restart on next use.** After an idle unload or a crash restart, reopening a document starts the service again. A request the person makes while it starts (Find References, Go to Definition, Rename and the like) is held (at most 32 across services) and sent once the server is initialised and the document is open on it; it is completed with an error, exactly once, if that start fails, is stopped or is cancelled. Queries the editor makes on its own (highlighting, folds, hints, hover, completion) are not held; they are asked again once the server is ready. No action from the person is needed (`a_request_after_an_idle_unload_restarts_the_server_and_is_answered`, `a_request_while_the_server_starts_is_answered_when_it_is_ready`).
10. **Short memory.** On Linux, when the system says that programs wait for memory, a server gives way whose files are all open but hidden for 5 minutes and which has run for 2 minutes; one at a time, 30 s apart. Showing such a file starts it again. A server with a shown file or an open request is never stopped for this. Windows and macOS have no reading of memory pressure yet ([why](../roadmap/phase-4h-validation.md#p4h-009-signals)), so there only the idle rule applies.
11. **Loading less ahead.** With the experiment `experiments.servers_load_less`, a provider may have its server load less before it is asked (`LanguageProvider::load_less_ahead`). Only rust-analyzer has such a mode ([what it saves and costs](../roadmap/phase-4h-validation.md#p4h-010-rust)). Changing the setting restarts only servers whose launch changes.
12. **Modes.** `language_servers.mode` is `adaptive` (the rules above, the default), `economy` or `full`. Economy applies rule 11 and stops a server whose files have all been hidden for 10 minutes, whatever the memory and on every system. Full lengthens the grace period of rule 6 to 30 minutes and has a server check the whole project where a provider knows how (`LanguageProvider::check_whole_project`; only Pyright). Neither changes what an answer holds: tests with the real rust-analyzer and Pyright compare the uses of a name in all three.
13. **Restored sessions.** A restored session opens only the shown tab of each group; hidden tabs start nothing until shown ([session restore](./lifecycle.md#session-restore)). Twenty restored tabs open one document.

These policies come from the active [profile](./profiles.md). Tests in `crates/ide-languages/tests/lsp_lifecycle.rs` cover sharing, grace-period reuse, eviction, the hard limit, missing servers, crash restarts, restart limits, and that stop and shutdown leave no descendant processes.

## Syntax analysis limits

Measurements showed that a Tree-sitter tree uses about 40 bytes per source byte and that re-parsing very large flat files can take tens of milliseconds (see [performance](../performance.md)). So:

| Limit | Value | Effect |
|---|---|---|
| Syntax size limit | 1 MiB | Larger files open as plain text; the status bar says why. |
| Where parsing runs | syntax worker thread | Typing never waits for a parse; older highlights are shifted through the edits until fresh ones arrive. |
| Superseded parse | abandoned | A parse is stopped as soon as newer text arrives and restarted from the latest snapshot. |
| Edits queued per document | 1024 | More means a full reparse instead of an unbounded queue. |
| Highlight window | 256 KiB, 20 000 spans | Only the visible lines plus a screen either side are queried. |
| Mapped edits for stale highlights | 256 | More hides highlighting until the worker catches up, rather than guessing. |

The 1 MiB limit stays: it bounds the memory of one tree (about 40 MiB). Lifting it needs viewport-limited parsing; it is on the [backlog](../roadmap/backlog.md).

## Other bounded resources

| Resource | Bound |
|---|---|
| Explorer | One directory per expansion; 5 000 entries per directory shown. |
| Documents | 64 MiB per file; undo history 10 000 steps. |
| Decorations | Visible lines only; 2 000 per provider; lines over 4 096 chars skipped. |
| Rendering | Visible lines only; 10 000 chars per line drawn. |
| Server stderr | Last 40 lines. |
| AI context | 16 000 chars of selection. |
| Extensions | 256 per directory, 256 KiB manifests, 64 contributions per kind. |

## Measuring

The status bar shows PSS (or RSS) of the IDE plus all child processes on Linux. `sorite-perf` and `sorite --perf-idle-memory` report the same per process; see [benchmarking](../development/benchmarking.md).
