---
title: "ADR 0102: Agent process containment"
---

# ADR 0102: Agent process containment

- Status: **Proposed** (AG-012 follow-up, 2026-12-19). For owner review before any implementation. Amends [ADR 0012](./0012-process-supervision.md) and [ADR 0077](./0077-controlled-agentic-debugging.md); uses register entry E-02 of [ADR 0064](./0064-unsafe-rust-exception-policy.md) as already approved in principle and asks for **no new `unsafe`**.
- Owner brief: AG-012 answer of 2026-12-19, "Accept after closing containment gaps" ([ledger](../roadmap/agentic-operation-validation.md#ag-012-containment-proposal)).

## Context

AG-011 left three containment gaps for agent-owned processes (debug adapters and the programs they launch; agent tasks and tests stay out until AG-013):

| Gap | Today |
|---|---|
| Linux and macOS: Sorite crashes or is killed | The agent's process group is tied to nothing: an adapter and its debuggee keep running |
| Linux and macOS: a descendant leaves the process group (`setsid`, double fork) | Not tracked; survives every cleanup |
| Windows: a child starts a grandchild before job assignment | The grandchild escapes the kill-on-close job (E-02 not implemented) |
| All platforms: CPU, memory, process count | No limit; the charter's budgets bound what the agent asks, not what the program uses |

The owner asked for a proposal covering crash and lifecycle cleanup on each platform, E-02, enforced versus advisory limits, every cleanup trigger, preservation of person-owned resources, PID reuse and late-operation races, and bounded overhead with nothing running while AI is off.

## Decision (proposed)

### 1. One supervisor process per agent-held tree (Linux, macOS)

An agent-held tree is no longer a direct child of Sorite. Sorite starts a small **supervisor process**, and the supervisor starts the adapter. The supervisor is Sorite's own executable started again with a hidden first argument (`sorite --process-supervisor`), handled before any window, allocator tuning or session code runs, so no new binary is packaged.

```mermaid
flowchart LR
  S[Sorite] -- control socket --> V[Supervisor<br/>subreaper on Linux]
  V --> A[Debug adapter]
  A --> D[Debuggee]
  A -. setsid / double fork .-> E[Escaped descendant]
  E -. reparented on Linux .-> V
  S -- adapter stdio, passed over the socket --> A
```

- **Why a process.** Only a process that outlives Sorite can clean up after Sorite dies. A parent-death signal set in each child would need `pre_exec` (`unsafe`, like the unapproved E-04), covers only the direct child, and fires when the spawning *thread* exits.
- **Why one per tree.** Everything the supervisor inherits belongs to that tree, so cleanup never has to guess which tree an orphan came from, and a tree the person takes over can be released on its own. The number of supervisors is bounded by the existing global limit (one live agent-owned debug session, D9) and, from AG-013, by the agent concurrency limits.
- **Channel.** Sorite creates a Unix socket pair; one end is the supervisor's stdin. The supervisor spawns the adapter with pipes and sends the Sorite-side pipe ends back over the socket (`SCM_RIGHTS` through `rustix`, safe), so DAP traffic goes straight between Sorite and the adapter with no copying through the supervisor. Messages are length-prefixed, bounded (64 KiB), versioned, and every command carries the tree id and Sorite's generation for it.
- **Everything safe Rust.** `rustix` offers `set_child_subreaper`, `set_parent_process_death_signal` (for the calling process), `getppid`, `waitid`, `kill_process_group` and `sendmsg`/`recvmsg` with ancillary file descriptors as safe functions; `std` covers spawning. No `unsafe` and no new dependency (rustix is already used by `ide-process`).

### 2. Linux

| Concern | Mechanism |
|---|---|
| Sorite dies (crash, `SIGKILL`, OOM kill) | Primary: the control socket reads end-of-file. Secondary: the supervisor sets its own parent-death signal (`SIGTERM`) at start, then checks `getppid()` against the expected parent and exits if they differ (closes the race where Sorite died before the call). The supervisor is spawned from a long-lived Sorite thread, because the signal follows the spawning thread. |
| Descendants | The supervisor is a **child subreaper**, so a descendant that leaves the group by `setsid` or double fork is reparented to it instead of to init. On cleanup it kills the tree's process group, then every remaining child it has (direct or reparented), then reaps. |
| PID reuse | Everything the supervisor signals is its own child (direct or reparented) and not yet reaped, so its pid cannot be reused; the root is held as an unreaped zombie (`waitid(WNOWAIT)`) exactly as `ide-process` does today. Nothing is signalled by a pid read from elsewhere. |
| Supervisor fails | Sorite sees the socket close or the supervisor exit. It ends the agent session (`EndReason::Containment`), refuses new agent debugging until a supervisor starts cleanly, and reports **containment degraded**. The adapter and debuggee were reparented to init and cannot be signalled safely by Sorite (not its children); Sorite records their pids and start times in the audit for the person. Residual risk, stated. |
| Both die at once | (Machine reset, a kill of Sorite's whole process group by the person.) Not covered; stated. |

### 3. macOS

| Concern | Mechanism |
|---|---|
| Sorite dies | The control socket reads end-of-file (no parent-death signal on macOS). |
| Descendants | No subreaper exists. The supervisor walks its descendants with `proc_listchildpids` (already approved read-only under E-06) every 500 ms **while the tree is alive**, remembering each pid with its start time. On cleanup it kills the process group, then each remembered descendant after re-checking the start time. |
| PID reuse | Children of the supervisor are safe as on Linux. Remembered grandchildren are re-identified by start time immediately before the signal; a window of microseconds between the check and the signal remains (macOS has no pidfd). Stated. |
| Supervisor fails | As on Linux. |

### 4. Windows: E-02 and the job object

No supervisor process: a kill-on-close job is kernel supervision, closed when Sorite exits for any reason (crash and forced termination included), which AG-011 already verified on CI.

- **E-02 as approved in principle**, unchanged scope: spawn with `CREATE_SUSPENDED` added to the caller's flags (`CREATE_NO_WINDOW` preserved), assign to the job, find the single thread with `CreateToolhelp32Snapshot`/`Thread32First`/`Thread32Next`, check it belongs to the child's pid and is the only one, `OpenThread(THREAD_SUSPEND_RESUME)`, `ResumeThread` and require that it returns 1 (suspended exactly once), `CloseHandle`. Only the register's listed operations, in `ide-sys`, behind `spawn_in_job(&mut Command) -> io::Result<(Child, Job)>`.
- **Failure cleanup:** any failure before resume kills the suspended child (`Child::kill`), which never ran an instruction of its own, and returns the error; the old spawn-then-assign path stays compiled and tested as the fallback the register names, used only when E-02 is not built (it is never a silent downgrade at run time: a failed suspended start is an error).
- **Nested jobs:** Sorite may already run inside a job (Windows Terminal, CI runners). Windows 8 and later nest jobs; the test suite runs inside the GitHub runner's job, and a test creates an outer job explicitly. The job never sets `JOB_OBJECT_LIMIT_BREAKAWAY_OK` or `SILENT_BREAKAWAY_OK`.
- **Sorite dies during creation:** between `CreateProcess` and job assignment the child is suspended and executes nothing; if Sorite dies in that window the suspended process stays until logoff. A test covers the window; the residual is documented (std's stable API cannot set `PROC_THREAD_ATTRIBUTE_JOB_LIST`, which would close it; adopted when that stabilises).
- **Scope:** E-02 applies to every process `ide-process` spawns, as the register entry intends (npm shims for language servers hit the same window), not only agent trees. Terminals (`portable-pty`) keep the gap as the register already records.
- E-02 becomes **Approved** only after implementation, the UP-004 validation list and an independent soundness review (ADR 0064). Nothing here widens its operations.

### 5. Limits: enforced, monitored, unavailable

Each agent-held tree gets limits from the charter (new budgets with provisional defaults, like D9): **memory 4 GiB, 64 processes, CPU 2 cores and 30 minutes of CPU time per session.** Every limit is reported in the session view as *enforced by the system*, *enforced by Sorite* (monitored, then the tree is stopped on breach) or *unavailable*, per platform and per machine.

| Limit | Linux | macOS | Windows |
|---|---|---|---|
| Memory | System: cgroup v2 `memory.max` when a delegated user cgroup exists (the supervisor is started inside a transient scope with `systemd-run --user --scope -p MemoryMax=… -p TasksMax=… -p CPUQuota=…`, a plain process start). Otherwise Sorite: the supervisor sums the tree's resident memory from `/proc` every second and stops the tree on breach. | Sorite: E-06 accounting every second, stop on breach. | Sorite: job accounting (`query_process_id_list`, per-process memory counters) every second, stop on breach. A kernel job memory limit needs `JOB_OBJECT_LIMIT_JOB_MEMORY`, which the safe `win32job` crate does not expose: **unavailable** unless that safe API is added upstream (preferred) or a new exception is approved separately. |
| Processes | System: cgroup `pids.max` (same scope). Otherwise Sorite: count of the supervisor's descendants. | Sorite: descendant count from the walk above. | Sorite: job process list count. Kernel `ACTIVE_PROCESS` limit: as memory (upstream or separate approval). |
| CPU rate | System: cgroup `cpu.max`. Otherwise **unavailable** (only reported). | **Unavailable** (reported). Below-normal priority is applied (`setpriority`, safe). | System: job affinity to two cores and below-normal priority class (`win32job`, safe). |
| CPU time | System per process: `RLIMIT_CPU` set by the supervisor on itself before spawning (inherited). Sorite: tree total from `/proc`. | Same as Linux, with E-06 for the total. | Sorite: job accounting total CPU time. |
| Core dumps | `RLIMIT_CORE` 0 (system). | `RLIMIT_CORE` 0 (system). | Not applicable. |

Monitoring runs on the supervisor (Linux, macOS) or on one Sorite worker thread for all agent jobs (Windows), at one sample a second, **only while an agent-held tree is alive**; a breach stops the tree through the normal cleanup path and ends the session with `EndReason::Limit(kind)`.

### 6. Every end runs one cleanup path

| Trigger | What happens |
|---|---|
| Completion, cancellation, expiry, permission revocation, AI turned off | Existing `agent_cleanup` (AG-011) first ends DAP politely, then sends `Terminate(tree, generation, grace)`; the supervisor sends `SIGTERM` to the group, waits the grace, then `SIGKILL` to the group and every remaining child (Linux, macOS); Windows closes the job. |
| Adapter crash | The supervisor sees its root exit, kills what is left of the tree, reports, and exits; Sorite's existing adapter-crash path ends the session. |
| Sorite crash or forced termination | Section 2 and 3 (end-of-file, parent-death signal) or the job closing (Windows). |
| Supervisor crash | Section 2 (containment degraded). |
| Limit breach | Section 5. |

### 7. Person-owned resources and takeover

- Person-held processes never run under an agent supervisor and are never signalled by one: cleanup addresses only trees the supervisor started, by holder, never by pid or name (ADR 0076, unchanged).
- **Takeover** keeps the existing order (generation bump, reconcile the debugger's actual state) and adds one step before the person is given control: `Transfer(tree, new generation)` to the supervisor, acknowledged. From then on the supervisor treats the tree as the person's: limits are lifted (cgroup scope limits set to `max`; Windows job limits cleared with `set_extended_limit_info`, kill-on-close kept), no agent cleanup touches it, and if Sorite dies the supervisor **releases** the tree instead of killing it, so a transferred session behaves exactly like any other person-owned session on that platform. The supervisor then lives only as long as that tree (one small process). Breakpoints and session state move as today (AG-007, AG-010).
- Any command whose generation is older than the supervisor's current one is refused and logged (late operations after takeover, expiry or revocation cannot touch the tree).

### 8. Costs and AI off

- Nothing is created at start-up, and nothing at all while AI is off or no agent session holds a process: the supervisor is started with the first agent-held tree and exits with it. No polling on Linux and Windows except the one-second limit sample while a tree is alive; macOS adds the 500 ms descendant walk in the same window.
- Budget to verify on implementation (advisory): supervisor resident memory under 4 MiB, start under 20 ms, sampling under 1% of one core. Measured and recorded with environment; no CI gate.

### 9. AG-011 findings F7 and F9

- **F7, route endpoint per call:** fix. Agent requests carry the endpoint the AI host resolved for that request; `evaluate` compares provider, model **and endpoint** with the charter on every call instead of copying the charter's endpoint, and refuses and ends the session on a mismatch (`Revocation::RouteChanged`). The existing route-change hook stays as the early path.
- **F9, run record after takeover:** fix. Takeover sets the run session's holder to the person in the same step as the debug session (same generation), so the Run view's stop and `rerun_last` act on the person's run; `rerun_last` stops only runs whose holder matches the caller.

### 10. Not changed

The adapter-specific, fail-closed inspection policy stays exactly as accepted at AG-011: no new adapter versions, operation classes, expression evaluation, attach, sensitive memory reads or runtime modification. Agent debugger access stays test-build only until the final AG-012 acceptance; Stage C is not started.

## Alternatives considered

- **Parent-death signal per child via `pre_exec`.** Needs `unsafe` (an E-04-like exception), covers the direct child only and follows the spawning thread. Rejected.
- **One shared supervisor for all agent trees.** Fewer processes, but reparented orphans cannot be attributed to a tree, so releasing a transferred tree while killing another becomes guesswork. Rejected for per-tree supervisors, which the global limits keep few.
- **Sorite as subreaper, no supervisor.** Catches escapes while Sorite lives, but nothing survives Sorite to clean up after a crash, and Sorite would reap every orphan of every tool it runs. Rejected.
- **Kernel job limits on Windows now.** Needs `SetInformationJobObject` with classes `win32job` does not wrap: new `unsafe`. Not proposed; upstreaming a safe API is preferred.
- **Containers or sandboxes (namespaces, App Sandbox, AppContainer).** Real isolation, but much larger scope, platform-specific privileges and effects on debugging. Out of scope; containment here is about lifetime and resources, not confidentiality.

## Consequences

- Closes the Linux and macOS crash-orphan gap and the Linux escape gap; narrows the macOS escape gap to the start-time check window; closes the Windows start window once E-02 is approved.
- Limits are honest per platform; some are unavailable and say so.
- One extra process per live agent tree; a new protocol between Sorite and the supervisor (versioned, bounded) and an adapter transport that receives its pipes from the supervisor.
- Residual risks: supervisor and Sorite dying together; supervisor crash leaves the tree unsignalable by Sorite; macOS check-to-signal window; Windows suspended stray if Sorite dies during creation; descendants that deliberately break away on Windows with breakaway rights granted by another job.

## Validation (on implementation)

Adversarial lifecycle tests on all three systems (extended CI): Sorite killed with `SIGKILL` and through the Windows equivalent during launch, while stopped at a breakpoint and while the debuggee forks; supervisor killed; debuggee that double-forks, calls `setsid`, forks in a loop up to the process limit, allocates past the memory limit and spins on CPU; cancellation, expiry, revocation and AI off during each; takeover racing a cleanup and a late command after takeover; pid reuse pressure (fork storm while cleanup runs); nested Windows job; E-02 validation list (thread identity, flag preservation, suspension count, failure cleanup, parent dying during creation). Plus the overhead measurement in section 8 and the AI-off baseline (nothing started).
