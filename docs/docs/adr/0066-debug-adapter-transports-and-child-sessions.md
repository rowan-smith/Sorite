# 0066: Debug adapters as loopback servers, through language servers, and their child sessions

- Status: Accepted by the owner on 2026-12-11, with the amendments below (Phase 3 task 019)
- Date: 2026-12-11
- Builds on [0052](./0052-core-invalidation-events.md) (invalidations), [0054](./0054-subsystem-ownership.md) (subsystems), [0057](./0057-execution-targets-and-remote-boundaries.md) (execution targets) and [0063](./0063-run-configurations.md) (run configurations)

## Context

Until 019 every debug adapter was a child process speaking DAP over stdio, and there was one session at a time. Two of the six ecosystems do not work that way:

- **Java:** the standard debugger (java-debug) is a plugin of Eclipse JDT LS. The language server resolves the class path and starts the adapter, which answers on a TCP port.
- **JavaScript and TypeScript:** js-debug runs as a DAP server. It launches Node.js itself and asks the client to start one more session per process it finds (`startDebugging`).

People also need several sessions at once (a backend and a frontend), and Debug must take a run configuration's options like Run does.

## Decision

- **Provider contract 3.2 adds a transport to `LaunchPlan`.** `Stdio` (unchanged), `Server` (the host starts the adapter, reads a port it prints, connects) and `LanguageServer` (the host asks the language's server, through `workspace/executeCommand`, to resolve launch arguments and start the adapter, then connects to the port it answers). Providers before 3.2 keep stdio.
- **Loopback only, checked at the listener.** A printed or answered port is used only on `127.0.0.1`, `localhost` or `[::1]`, and the host connects to `127.0.0.1`. Before connecting, the host checks where the adapter actually listens: on Linux every listener on that port in the kernel's tables, and everywhere a connection to the port on this computer's own outward addresses. An adapter that listens anywhere else is refused.
- **Loopback is not authentication.** Any local process can reach a loopback port. Adapters therefore run only for trusted folders and only for the session's life, and an adapter's own client token is sent first where it has one (java-debug after 0.53.1: `{host, port, authToken}` from JDT LS, `ServerHandshake` in the plan). The token is never shown or logged.
- **Child sessions are joined, never started blind.** A server adapter's `startDebugging` becomes a child session on the same server, shown under its parent; stopping a parent, or revoking trust, ends its children. A child's configuration may only name the debugger type (the parent's), a display name, the request and the adapter's own correlation keys (`__`-prefixed short values); a program, process id, port, host, arguments, variables or folder is refused, so a child never widens what the parent was allowed to run and never attaches anywhere. At most four wait at once, each bounded. `runInTerminal` stays refused until an authorised, supervised implementation exists.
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

## Amendments 2026-12-11 (owner approval)

The owner accepted the architecture (stdio, loopback server and language-server adapters; supervised lifecycles; capability negotiation; parent and child sessions; core ownership; providers decide adapters) and asked for:

| # | Requirement | Where | Status |
|---|---|---|---|
| 1 | Keep the provider architecture; no extra debugger protocols in the core | This ADR | Kept |
| 2 | Adapters must listen on loopback only (checked, not assumed); document endpoint trust; children never widen the parent's scope; child launch and attach reviewed; bounded, cancellable, deterministic cleanup; `runInTerminal` refused; regression tests | 019 follow-up | Done (decision above; tests in the ledger). java-debug 0.53.1, the latest release, listens on every interface and is refused: Java debugging waits for a release with the token protocol (P4-026) |
| 3 | A cross-platform attach policy: ownership, elevated processes, process id reuse, explicit intent; detaching never ends the process | 019 follow-up | Done: `ide_core::attach` (below); Windows and macOS checks run in CI only |
| 4 | Hot reload and hot swap deferred to P2 as optional, negotiated provider features (.NET Hot Reload, JVM HotSwap, JavaScript live edit) | P4-026 | Approved deferral |
| 5 | Java and Node.js attach, browser debugging, Python module launch stay on the roadmap | P4-026 | Planned |
| 6 | Four live sessions, provisional | P4H-010 | Review planned |
| 7 | Real C# and Node.js results in extended CI; platform verification kept; native Debugger workspace at the agreed point; observed, evaluated and predicted values stay distinct; no implicit AI control | Ledger, P4-026, P4-041, NF | Recorded |

**Attach policy** (`ide_core::attach`): attaches come only from the person's own action naming the process; never from an adapter or an agent. The process must be the person's own and not elevated: on Linux every user and group id must match and it may hold no capability Sorite lacks; on macOS its effective, real and saved user ids must match (`ps`); on Windows `tasklist` must show it running as the person, and one whose owner cannot be read (elevated or another user's) is refused. A picker passes back what it showed, and the process is refused if its name or start time changed (the number was reused; Windows compares the name only). Process 0, Sorite itself and the Windows system processes are never attached. Detaching sends `disconnect` with `terminateDebuggee: false`. The operating system and the adapter check again.
