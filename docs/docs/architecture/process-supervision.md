---
title: Process supervision
---

# Process supervision

Every external program the IDE runs for you (language servers and [tasks](./tasks.md); later debug adapters) is started by the `ide-process` supervisor. It answers one question: **how** does a process run and stop safely? Whether it may run at all is decided by [workspace trust](./security.md#permissions) before the supervisor is called.

## What the supervisor guarantees

- **Typed launch.** Program, argument list, working folder and environment are explicit. Nothing goes through a shell, so file names and arguments are never interpreted.
- **Minimal environment.** Only an allowlist reaches the child: `PATH`, home and temp folders, locale, proxy and certificate settings, and toolchain variables (`CARGO_*`, `RUSTUP_*`, `RUST*`, `DOTNET_*`, `NUGET_*`, Windows system folders). Any variable whose name looks like a secret (`TOKEN`, `SECRET`, `PASSWORD`, `API_KEY`, `AUTH`, …) is dropped even if allowlisted. Callers add what a tool needs explicitly.
- **Owned process tree.** Stopping a process stops everything it started.
- **Bounded output.** stderr is always drained: by default only the last lines are kept, each truncated, with credential-looking values redacted; a caller that wants the whole stream (the task runner) takes it as a pipe and must drain it within its own bounds. Captured stdout has a byte limit; the rest is drained and dropped, so a noisy child can neither fill memory nor block on a full pipe.
- **No windows.** Supervised processes are never interactive. On Windows every child starts with `CREATE_NO_WINDOW`: it gets a console without a window, and so do its own children. The integrated terminal is the interactive path (a pseudo console, below), and debug targets are started by their adapters (`internalConsole`).
- **Counted.** Launches, launch failures, failed exits, processes running and the most at once are counted for the whole application and per owner (`git`, `toolchains`, a server id). Failures are logged with the executable's file name, the owner, the elapsed time, the exit status and the OS error code, at most 20 a minute; arguments are never logged.
- **Nothing blocks the UI.** `kill` and `terminate` only send signals. A monitor thread per process waits, removes leftovers and reaps; a watchdog enforces deadlines and the forced kill after a graceful stop.

```mermaid
sequenceDiagram
  participant O as Owner (e.g. LSP manager)
  participant S as Supervisor
  participant M as Monitor thread
  participant P as Process tree
  O->>S: spawn(spec)
  S->>P: start in its own group / job
  O->>P: protocol shutdown (LSP shutdown/exit)
  O->>S: terminate(grace) or kill
  S->>P: SIGTERM, then SIGKILL to the group
  P-->>M: root exits
  M->>P: kill leftovers in the group
  M->>M: reap root, collect bounded output
  M-->>O: exit report (reason, status, stderr tail)
```

## Holders

Every tree also has a holder: the person (the default, and every process today) or an agent session ([ADR 0076](../adr/0076-bounded-agent-sessions.md)). `Supervisor::held(holder)` lists a holder's live trees and `Supervisor::terminate_held(holder, grace)` asks each of them to stop and kills it after the grace period, without waiting. Trees of any other holder are untouched, and nothing is chosen by process id or name. The holder sits beside `Owner`, which still names the provider operation.

## Agent-held trees: a supervisor each (Linux and macOS)

An agent-held tree never starts directly ([ADR 0102](../adr/0102-agent-process-containment.md)). `Supervisor::spawn` starts a small supervisor process (the application itself as `sorite --process-supervisor`), passes it the tree's stdin, stdout and stderr pipes over a socket pair, and the supervisor starts the root with them. Protocol traffic still goes directly between Sorite and the adapter. Without a configured supervisor program an agent-held start is refused, never run directly.

```mermaid
flowchart LR
  S[Sorite] -- control socket --> V[Supervisor]
  S <-- stdio pipes --> A[Adapter tree]
  V -- starts, removes --> A
```

| Event | What happens |
|---|---|
| Stop, deadline, shutdown, holder terminated | Sorite asks the supervisor; it signals the root's group, waits the grace, kills the group, then (Linux, as subreaper) kills and reaps every orphan it adopted, in rounds, until none is left or 50 rounds / 5 s pass. What remains is reported as residual |
| The root exits | The rest of an agent tree goes with it |
| Sorite dies | The supervisor reads end of file (and, on Linux, gets its parent-death signal, caught through a self-pipe); it removes the tree and exits |
| The supervisor dies or stops answering | Sorite notices its exit, or a missing acknowledgement within 2 s, kills it and ends the tree's handle; the tree may be left (reported) |
| Takeover | `ProcessHandle::hand_over_to_person` moves the supervisor to the next generation in one step: older stop requests, even ones already sent, are refused; it restores the soft core-dump limit and from then on leaves the tree running when Sorite goes away, like the person's other trees |

### Budget and limits

Every agent-held tree of a workbench draws on one budget (`ide_process::budget::Pool`, `[ai.agent.limits]`). A launch reserves its holder's share under one lock before anything starts, so concurrent launches cannot together go over it; a second agent session is refused while one holds the budget (one live agent debug session, D9). The share returns when the tree's cleanup is confirmed, or at takeover.

| Tier | Where | What it means |
|---|---|---|
| Kernel | Linux with a systemd user session: a scope per tree, `supervisor` and `workload` child cgroups | Memory, processes and CPU rate are enforced by the kernel on `workload`, read back after they are set; `cgroup.kill` on `workload` never reaches the supervisor. A recreated cgroup (different inode) is never killed |
| Monitored | Everywhere else, and on top of the kernel tier | The supervisor samples the tree's memory, process count and CPU time (`sample_ms`, 1 s by default) and Sorite adds up every tree of the holder. Over the share, every tree of the holder stops with `ExitReason::LimitExceeded` and the limit named. Best effort at the sampling interval: usage between two samples is not seen |
| Unavailable | A limit the system cannot measure or enforce (CPU rate without cgroups) | Reported in the tree's containment notes, never claimed |

CPU time counts processes that already exited where the system counts them (cgroup `usage_usec`; else the supervisor's reaped children through `cutime`), and stays counted for the holder until its last tree ends. This is containment for agent sessions, not a sandbox.

### Residual records

Every agent-held tree has a record in the cache (`agent-trees/<tree>.rec`, private files) with its state (`agent`, `transferring`, `transferred`, `cleaning`), generation, supervisor and root identities and its verified cgroup. The owning Sorite holds `<tree>.lock` for as long as it owns the tree, and replaces the record atomically at every change. The record goes once cleanup confirmed every process gone or the tree was the person's.

Records are read only when AI is turned on or an agent session starts debugging, never in the background. A record whose lock is held belongs to a live Sorite and is never touched. Otherwise:

| State | Recovery |
|---|---|
| `transferred` | The person's tree: left running, record removed |
| `transferring` | Interrupted takeover: nothing stopped, reported |
| `agent`, `cleaning` | A supervisor still alive is left to finish. Else on Linux the recorded cgroup is killed only if its inode still matches, or the root only through a pidfd checked against its start time; elsewhere nothing is killed and the tree is reported |

A tree not confirmed gone blocks agent debugging until the person confirms it (`Ide::agent_residuals`, `Ide::confirm_agent_residual`).

Nothing of this exists until the first agent-held tree starts: no thread, no process. Windows uses job objects and a suspended start for every supervised spawn (E-02).

## Platforms

| Platform | Tree ownership | Notes |
|---|---|---|
| Linux, macOS, FreeBSD | New process group per child. The root is observed with `waitid(WNOWAIT)` and stays unreaped until the group has been killed, so its id cannot be reused and no unrelated process is ever signalled. | Graceful stop is `SIGTERM`, then `SIGKILL` after the grace period. |
| Windows | Job object with kill-on-close; closing the job kills every member. Created with `CREATE_NO_WINDOW`. | No polite signal: protocol shutdown comes first, then the job is closed after the grace period. A bare program name installed only as a `.cmd` or `.bat` shim (npm's `pyright-langserver`) is found on the absolute `PATH` entries; an `.exe` of the same name wins. |
| OpenBSD and others | Not supported: spawning fails closed. | |

:::warning[What ownership cannot cover]

- A descendant that deliberately leaves the tree (a daemon that starts its own session on Unix, or breaks away from the job on Windows) is not tracked.
- On Windows a child that starts a grandchild in the instant before it is assigned to the job could escape. The suspended start (register entry E-02 of the [unsafe exception register](../development/unsafe-exceptions.md), approved 2026-12-19) closes this for every supervised spawn: the child is in its job before it runs. Terminals started through `portable-pty` keep the gap, and a hostile process of the same user can still race the start (ADR 0102 section 4, residuals).
- If waiting for the root fails, no signal is sent to its group any more: the root may already be gone and its id reused.
- Linux runs every test against the real kernel. macOS and Windows run the full test suites in the extended CI tier, and the real language tools in a manual job ([Phase 2 hardening, task 010](../roadmap/phase-2-hardening.md)); FreeBSD is type-checked only.

:::

## Who gives way {#gives-way}

Builds, checks, restores and test runs give way with everything they start (`ProcessSpec::gives_way`), so that they cannot starve Sorite or a language server that starts. On Linux and macOS their process group gets nice 10; on Windows their job runs below normal priority. They have every processor that nothing else wants. Programs you run or debug, terminals and language servers keep normal priority. [Measured](../roadmap/phase-4h-validation.md#p4h-010-builds): beside four builds, rust-analyzer is ready after 24 s, where it took 58 s.

A build daemon that such a build starts (Gradle, MSBuild) keeps the lower priority for later builds.

## When Sorite itself is killed {#sorite-killed}

| Programs | Linux, macOS | Windows |
|---|---|---|
| Of agents | Their supervisor removes the tree | Their job ends them |
| Language servers | Their input ends, and they end by themselves: rust-analyzer, Pyright and the TypeScript server within 2 s | Their job ends them |
| Tasks and programs you run | They go on, like programs started in a terminal that was detached; Sorite does not find them again | Their job ends them |

`when_sorite_is_killed_its_language_server_ends` checks this with a stand-in server on every system. A server that hangs while its input ends would stay.

## Why no console windows

The released Windows application is a GUI-subsystem program: it has no console. Windows gives a console program started by such a parent a new, visible console window, unless the parent asks for none. With Windows Terminal as the default terminal, each of those windows is a Windows Terminal window that takes focus; a program that has already exited shows `0x800700E8` (the pipe is being closed). Debug builds have a console, so developers never saw it.

Focus coming back to the IDE refreshed every Git status, which started Git again, which opened more windows: a loop. Three things now stop it, so that a window appearing for any reason cannot drive launches:

```mermaid
flowchart LR
  F[Window regains focus] -->|at most once per 5 s| R[Status read due]
  W[Watcher: file changed] -->|debounce, not postponed| R
  R -->|one read in flight per repository| G[git status]
  G -->|failed| B[Back-off 2 s, doubling to 5 min]
  B --> R
```

- `CREATE_NO_WINDOW` on every supervised child (this page).
- [Version control](./version-control.md#how-it-runs) folds focus refreshes and backs off after failures.
- [Toolchain discovery](./toolchains.md) remembers version and registry reads.

The regression test runs supervised programs from a GUI-subsystem helper (`ide-gui-parent`), never from the test runner's console, and asks Windows for the console window of the child and of the child's child: both must be zero.

:::tip[Checking on a Windows machine]

Start the release build from Explorer, open a Git workspace with Python, JavaScript or .NET files, switch windows a few times, save files and open the toolchain view. Do it once with Windows Terminal and once with Console Host as the default terminal (Settings, System, For developers, Terminal). No window should appear and the IDE should keep focus. Then check that the integrated terminal and debugging still work.

:::

## Terminal sessions

Terminals are spawned by `portable-pty`, whose shell leads a new session. `ide_process::session::SessionTree` owns it with the same rule as the supervisor: signals only while the leader is unreaped.

| Platform | Closing | After the shell exits |
|---|---|---|
| Linux | Kill the shell's group | Every process of the session is killed (found in `/proc`, re-checked and signalled through a pidfd), then the shell is reaped |
| macOS, FreeBSD | Kill the shell's group | The shell's group again; other job groups only get the hang-up |
| Windows | Close the kill-on-close job | Close the job |

Input still queued for a program that never reads it is discarded once the session is gone, so no writer thread stays blocked. Starting fails closed if the session cannot be owned, and a later start-up failure kills the shell before returning.

## Environment

Tasks and debug adapters inherit the environment without variables whose names look like secrets (`TOKEN`, `SECRET`, `PASSWORD`, `API_KEY`, `CREDENTIAL`, `AUTH`, `SESSION`, …). The names that only say where the desktop is (`XAUTHORITY`, `DBUS_SESSION_BUS_ADDRESS`, `DESKTOP_SESSION`, `GDMSESSION`, `XDG_SESSION_*`) do pass, because a program with a window cannot start without them; an agent's socket such as `SSH_AUTH_SOCK` does not. Language servers get only an allowlist of toolchain and system variables. Variables set explicitly in a task's or server's configuration are passed as given. A variable that the AI settings name as a key (`api_key_env`) is withheld from all of them, whatever it is called (`ide_process::withhold_variables`). Terminals inherit everything, because they are the user's own shell.

On Windows a service's program gets the folder of installed programs as `ProgramData`: every user can write to the real one, and older Docker versions start plugins from there.

## Language servers

The [language-service manager](./lazy-loading.md) keys services by workspace root and server id and stops them through the supervisor:

- Idle eviction, trust revocation and workspace switches send `shutdown`/`exit` and kill the tree after the shutdown timeout. A workspace switch does not wait.
- Application exit kills and reaps every remaining tree within a fixed deadline.
- Each start has a generation; events from an older process are ignored.

See [ADR 0012](../adr/0012-process-supervision.md) for the decision and alternatives.
