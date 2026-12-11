# 0066: Debug adapters as loopback servers, through language servers, and their child sessions

- Status: Proposed (Phase 3 task 019; awaiting the owner's review)
- Date: 2026-12-11
- Builds on [0052](./0052-core-invalidation-events.md) (invalidations), [0054](./0054-subsystem-ownership.md) (subsystems), [0057](./0057-execution-targets-and-remote-boundaries.md) (execution targets) and [0063](./0063-run-configurations.md) (run configurations)

## Context

Until 019 every debug adapter was a child process speaking DAP over stdio, and there was one session at a time. Two of the six ecosystems do not work that way:

- **Java:** the standard debugger (java-debug) is a plugin of Eclipse JDT LS. The language server resolves the class path and starts the adapter, which answers on a TCP port.
- **JavaScript and TypeScript:** js-debug runs as a DAP server. It launches Node.js itself and asks the client to start one more session per process it finds (`startDebugging`).

People also need several sessions at once (a backend and a frontend), and Debug must take a run configuration's options like Run does.

## Decision

- **Provider contract 3.2 adds a transport to `LaunchPlan`.** `Stdio` (unchanged), `Server` (the host starts the adapter, reads a port it prints, connects) and `LanguageServer` (the host asks the language's server, through `workspace/executeCommand`, to resolve launch arguments and start the adapter, then connects to the port it answers). Providers before 3.2 keep stdio.
- **Loopback only.** A printed or answered port is used only on `127.0.0.1`, `localhost` or `[::1]`; the host always connects to `127.0.0.1`. Nothing listens on another interface.
- **Child sessions are joined, never started blind.** A server adapter's `startDebugging` becomes a child session on the same server, shown under its parent; stopping a parent stops its children. At most four wait at once, and each configuration is bounded. `runInTerminal` stays refused.
- **The language server is held, not owned.** While a session depends on it the server is kept running (a hold on the shared server manager); the hold ends with the session. Commands are typed data from the provider, answers are copied into the launch arguments by JSON pointer, and every step has a deadline.
- **Several sessions, one owner.** The debugger subsystem keeps up to four live sessions with one focus; stopping one never ends another. Every change is reported as the `Debug` invalidation.
- **Options are never dropped.** Contract 3.1 gives `DebugConfig` the run configuration's environment and working folder; a provider passes them or refuses the plan, and the host refuses options an adapter or an attach cannot take before starting.
- **Adapters are installed by the person.** Sorite finds java-debug and js-debug in documented folders or `$JAVA_DEBUG_HOME` and `$JS_DEBUG_HOME`; it does not download them.

## Consequences

- Java and Node.js debugging work without adapter-specific code in the core; any future server-style adapter needs only a provider.
- A Java session depends on JDT LS being healthy; if the server stops, the session fails with its reason.
- A child session has its own threads, breakpoints and console; the parent of a js-debug session shows no threads of its own.
- Hot reload is not part of this decision: DAP has no standard request for it (proposed P2 deferral).

## Alternatives considered

- **Start java-debug as a separate process.** Rejected: it needs JDT LS's project model and class path, which would mean running a second language server.
- **Use Node's inspector protocol directly.** Rejected: a second debugger protocol in the core, and no source-map or child-process handling.
- **Accept ports on any interface.** Rejected: a debugger on the network is remote code execution.
