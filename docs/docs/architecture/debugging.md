---
title: Debugging
---

# Debugging

Sorite debugs programs in six ecosystems through the [Debug Adapter Protocol](https://microsoft.github.io/debug-adapter-protocol/specification) (DAP). You install the adapter; Sorite starts it only when you start debugging, and only in a trusted folder.

| Language | Adapter (licence) | What is debugged | Set up |
|---|---|---|---|
| Rust | `lldb-dap` from LLVM 18 or newer (Apache-2.0 with LLVM exception); `lldb-dap-<version>` names are found too | An executable a Cargo build reported | Install LLDB from your system packages (`apt install lldb-18`) or [llvm.org](https://releases.llvm.org) |
| C and C++ | `lldb-dap`, else GDB 14 or newer (`gdb -i=dap`) | An executable a CMake, Meson, Make or compiler task reported | System packages |
| C# | [netcoredbg](https://github.com/Samsung/netcoredbg) (MIT) | An assembly a `dotnet build` reported | Download a release and put `netcoredbg` on `PATH` |
| Python | [debugpy](https://github.com/microsoft/debugpy) (MIT), run by the project's chosen interpreter | A `.py` file | `python -m pip install debugpy` in the environment you chose |
| Java | [java-debug](https://github.com/microsoft/java-debug) (EPL-1.0) newer than 0.53.1, a plugin of Eclipse JDT LS | A class with a `main` method | Put `com.microsoft.java.debug.plugin-<version>.jar` in `$JAVA_DEBUG_HOME` or `~/.local/share/java-debug`. Version 0.53.1, the latest release, listens on every network interface, so Sorite refuses it (see below) |
| JavaScript and TypeScript | [js-debug](https://github.com/microsoft/vscode-js-debug) (MIT), run by the project's Node.js | A `.js`, `.mjs`, `.cjs`, `.ts`, `.mts` or `.cts` file (TypeScript through Node's type stripping, Node 22 or newer) | Unpack the `js-debug-dap` release into `$JS_DEBUG_HOME` or `~/.local/share/js-debug` |

## Using it

- **Breakpoints:** click the gutter or press **F9**. A breakpoint can have a condition, a hit count or a log message (a logpoint prints instead of stopping). Function breakpoints stop on entry to a named function; data breakpoints stop when a value changes; exception filters (for example "uncaught") come from the adapter. Breakpoints are kept per workspace in `<config>/breakpoints.toml`. An option the adapter does not support is never sent: the breakpoint says why instead.
- **Start:** pick a target or a [run configuration](./run-configurations.md) and press **F5**. Debug takes the configuration's arguments, working folder, environment (secrets included, never shown) and toolchain like Run does; an option an adapter cannot take is named in the preview and refused when the session starts.
- **Tracepoints (P4-026):** an `output` event that names a source and line is counted against the logpoint there (where the adapter put it, else where it was asked for): a per-session hit count and the latest 50 messages, masked as the console masks them, kept while other breakpoints in the file change. Output without a location (debugpy 1.8) stays console output only.
- **Module launch (P4-026, contract 3.24):** `DebugRequest::Module` runs a module of the project by name (dotted names only, checked in the core and the provider). Python debugs it with debugpy's `module` from the project folder and runs it as `python -m` through a `module:<name>` task; other providers refuse it with `DebugRequest::module_refused` instead of starting something else.
- **Endpoint attach (P4-026, contract 3.26):** `DebugRequest::Connect` attaches to a program that already listens for a debugger, and `AdapterTransport::Endpoint` tells the host to connect to that port and start nothing (debugpy's `--listen` runs its own adapter there). For Node.js, js-debug is started as for a launch and connects to the inspector itself. See the endpoint rules under Security.
- **Pages (P4-037, contract 3.43):** `DebugRequest::Page` opens a page of this computer in an installed Chromium-based browser through js-debug's `pwa-chrome`. The core checks that the address is loopback, makes the browser's empty profile (a private temporary folder, `run_pages::PageProfile`) and deletes it when the session ends; a crash of Sorite leaves it to the system's temporary-file cleanup. js-debug talks to the browser over a pipe, so no debugging port is opened. The provider looks for the browser by file only, because some browsers open a window when asked for their version. A page's sources are never compared with the start of the session: a development server reloads them. The person's own action only; other providers refuse with `page_refused`.
- **Attach:** Rust, C, C++, C# and Python can attach to a running process you pick. It must be your own and not running with raised rights, and detaching leaves it running. An attach cannot change the process's environment or folder, so those options are refused.
- **While paused:** **F5** continue, **F10** step over, **F11** step into, **Shift+F11** step out, **F6** pause, **Shift+F5** stop, **Step Instruction** for native code. Up to four sessions run at once; the one that stops gets focus, and stopping one never ends another (except its own child sessions). **Stop All Debug Sessions** ends them all.
- **Value view (P4-037):** `ide_workbench::model::debug_value` lays out one paused value from the parts the debugger lists, through the same `variables` requests as the tree. Rows are read on their own only where the provider says that listing runs no program code (`Ide::debug_lists_values_without_code`: C, C++ and Rust); elsewhere the person asks for them. Lazy values are never read.
- **Threads and tasks (P4-037, contract 3.42):** three kinds of statement stay apart. Where a thread is comes from the debugger (`stackTrace`, which runs no program code; read while the tab is shown, for at most 64 threads). What it waits for is *derived* from function names the provider lists (`LanguageProvider::thread_waits`), and the tab says so. Tasks are *observed*: the provider's `task_query` is evaluated in the program only when the person asks, never for an agent, and `read_tasks` reads the answer. Nothing speculative is shown.
- **Threads and stacks:** pick any thread to see its stack. Async boundaries an adapter marks are shown as labels, not frames; library frames it marks as subtle are dimmed.
- **Variables and watches** are fetched when you open them. **Watch expressions** and the **debug console** are evaluated only when you ask: evaluating runs code in the program and can change its state. Console results can be opened until the program resumes.
- **Sources:** the loaded sources list follows the adapter; sources it serves without a file (generated or decompiled code) open read-only.
- **Native code:** the Registers scope, a read-only memory view (at most 64 KiB per read) and disassembly next to the source. Nothing is ever written to memory.

:::warning Source and running code can differ
At launch Sorite records a hash of the project's source files and, for a built program, when it was built. If the paused file has unsaved edits, changed since launch, or changed after the build, the panel says so: the lines shown may not be the code that runs.
:::

## How it works

```mermaid
sequenceDiagram
    participant UI as Frontend
    participant Core as ide-core
    participant S as ide-debug Session
    participant A as Adapter
    UI->>Core: start (target or configuration)
    Core->>Core: trust check, provider's LaunchPlan
    Core->>S: start (stdio, server or language server)
    S->>A: initialize
    A-->>S: capabilities
    S->>A: launch (provider's arguments)
    A-->>S: initialized (event)
    S->>A: setBreakpoints, setExceptionBreakpoints, configurationDone
    A-->>S: stopped (event)
    S->>A: threads, stackTrace, scopes
    S-->>Core: location
    Core-->>UI: Debug invalidation
```

- **`ide-debug`** is a UI-free crate. It frames messages with the shared bounded reader, validates every message, and runs one session's state machine: starting, launching, configuring, running, paused, stopping, ended or failed. Late, unknown and duplicate answers are ignored.
- **Suspend generations:** every stop and every resume starts a new generation. Frames, scopes, variables, console results, memory and disassembly belong to one generation; answers for an older one are dropped.
- **Bounded:** queues, pending requests, frames, variables, watches, breakpoints, console lines, loaded sources (5,000), served sources (16 of 4 MiB), memory reads (64 KiB), instructions (400) and child sessions (4) all have limits. A request without an answer in time fails on its own.
- **Providers decide the adapter.** Each language's debug provider (`LanguageProvider::debug_plan`, provider contract 3.2) returns a `LaunchPlan`: the adapter's command, its `adapterID`, its launch arguments and how to reach it. The core has no adapter-specific code.
- **Three ways to reach an adapter:**
  - **stdio:** the adapter is a child process (lldb-dap, GDB, netcoredbg, debugpy).
  - **server:** the adapter prints a loopback port (`127.0.0.1`, `localhost` or `[::1]` only) and Sorite connects to it (js-debug).
  - **language server:** the language's server starts the adapter. Sorite keeps the server running while the session lives, sends the plan's commands (for Java, `vscode.java.resolveClasspath`, then `vscode.java.startDebugSession`, which answers a port), copies answers into the launch arguments, then connects.
- **Addressed operations (AG-002):** every operation on a session also has a form that names its session, and optionally its thread and the stop it was issued against (`DebugTarget`): `debug_resume_at`, `debug_pause_at`, `debug_select_frame_at`, `debug_select_thread_at`, `debug_load_more_frames_at`, `debug_expand_at`, `debug_request_loaded_sources_at`, `debug_load_source_at` and `debug_disassemble_at`. The person's commands call them with the focused session. An operation naming a stop the program has since left is refused with `DebugOpError::Stale` and nothing is sent. With `ViewEffects::None` nothing in the person's view moves: no focus change, no editor opened or scrolled, no caret moved.
- **Who answers for a session:** each session has a holder, the person or an agent session (`Holder`, ADR 0076), and child sessions inherit it. Only the person's sessions take focus or move the editor when they start or stop. The adapter's process tree carries the same holder in the process supervisor, and `debug_stop_held` ends every session of one holder, chosen from the core's own records, never by process id or name. Agents cannot start sessions yet: the held launch exists only in test builds until AG-007, and the access-policy decision is AG-006's.
- **Child sessions:** an adapter that is a server may ask for another session (`startDebugging`, for example one per Node.js process). Sorite joins it on the same server and shows it under its parent. `runInTerminal` is always refused, and nothing else the adapter asks is run.

## Security

```mermaid
flowchart LR
    P[Person's action] --> C[Core: trust, provider plan]
    C --> L{Listens on loopback only?}
    L -- no --> R[Refused]
    L -- yes --> S[Session]
    S -- startDebugging --> K{Joins a target the adapter started?}
    K -- no --> R
    K -- yes --> CH[Child session, same scope]
```

- **Where adapters listen.** A server adapter must listen on loopback only. Sorite checks the listening sockets themselves, not only where it connects: on Linux every listener on the port in the kernel's tables, and everywhere a connection to the port on this computer's own network addresses. An adapter reachable from other computers is refused.
- **Loopback is not authentication.** Any program running on your computer can connect to a loopback port. So adapters run only for trusted folders and only while their session lasts, and where an adapter issues a client token (java-debug after 0.53.1) Sorite sends it before anything else. The token is never shown or logged.
- **Child sessions stay in scope.** A child's configuration may only name the debugger type (the parent's), a display name, the request and the adapter's own correlation keys. One that names a program, process, port, host, arguments, variables or folder is refused, so an adapter can never use a child to run or attach to something you did not start. Stopping a parent, or revoking trust, ends its children.
- **Attach policy** (`ide_core::attach`). Only your own action attaches, never an adapter or an agent. The process must be yours and not elevated: on Linux every user and group id must be yours and it may hold no capability Sorite lacks; on macOS its user ids must be yours; on Windows it must run as you, and one whose owner cannot be read (administrator or another user) is refused. A picker passes back the process it showed, and Sorite refuses if its name or start time changed since (the number was reused; Windows compares the name only). Sorite itself and system processes are never attached. The operating system and the adapter check again.
- **Endpoints** (`ide_core::attach::parse_endpoint`, `check_endpoint`). Only `127.0.0.1` and `localhost` (as `127.0.0.1`, never looked up) are accepted; other hosts wait for the owner's remote-development approval, and IPv6 loopback is not supported yet. Checked when the configuration is saved, when the plan is made and again when the session starts, whoever made the plan: a port that also listens beyond loopback is refused, and on Linux every listener on the port must belong to the person (`/proc/net/tcp` owners); elsewhere whose program listens cannot be read and the preview says so. An endpoint written in a shared (workspace) configuration file is used only after the person confirms it (`Ide::confirm_attach_endpoint`), for that session and that exact endpoint. Agents never attach to endpoints, and an `Endpoint` transport is refused for any request but `Connect`.
- **Agent access (P4-026 amendment):** tracepoints are read as part of the person's breakpoints only; module launches and endpoint attach have no ADR 0077 class, so agent sessions refuse configurations that use them.
- **Ending.** Detaching from an attached process never ends it (`terminateDebuggee: false`, no `terminate`). This also holds for the child sessions of an attached session, whatever the adapter asked for.
- **Ending:** stop asks `terminate` (when supported), then `disconnect`, then kills the adapter's process tree after a grace period. Revoking trust or opening another folder kills it at once.
- **Snapshots:** `Ide::debug_snapshot` gives a read-only copy of a stop for [predictive debugging](./prediction.md) and the AI tools. Watch and console results are never in it, and AI cannot control the debugger.

## Limits

- Hot reload and hot swap are not offered: DAP has no standard request for them, and none of the adapters on the verification machines (debugpy, lldb-dap, GDB) offers one. .NET Hot Reload, JVM HotSwap and JavaScript live editing stay carried from P4-026 ([ledger](../roadmap/phase-4-validation.md#p4-026-carried)).
- The attach and endpoint checks on Windows and macOS run in CI only so far; hardware verification is carried to P4-042.
- Java debugging needs a java-debug release newer than 0.53.1 (still the newest on Maven Central, November 2024); 0.53.1 listens on every network interface and is refused. The token protocol is implemented but not yet checked against a release.
- Java cannot attach yet. Node.js attaches by its inspector's address only, and processes the program starts are not followed. Pages are debugged in Chromium-based browsers only, and a page that is open already cannot be attached to. js-debug is not on the development machine, so its tests run in CI.
- Who holds a lock is not known, so a deadlock of threads is not proved, only visible as several threads that wait for one. A circle of asyncio tasks is reported. debugpy hides library functions, so Python threads have a line but no wait.
- The **Value** tab ([guide](../guides/debugging.md#value-view)) knows lists, objects, JSON and XML. Extensions cannot contribute a layout for a type of their own yet.
- Tracepoint counts need an adapter that names the line of logpoint output; debugpy 1.8 does not.
- Endpoints are IPv4 loopback only; other computers wait for remote development.
- The debugger view is built natively on the unified shell, in the Debugger workspace of the bottom dock; until then the WebView and egui panels show the earlier subset.
