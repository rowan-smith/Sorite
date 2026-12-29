---
title: "ADR 0102: Agent process containment"
---

# ADR 0102: Agent process containment

- Status: **Accepted** (2026-12-21), with the recorded platform limitations and the provisional resource budgets ([acceptance](#acceptance-2026-12-21)). Accepting containment did not by itself authorise agentic debugging in normal sessions. The owner authorised that separately on 2026-12-22, for Linux and Windows, together with Stage C ([ADR 0077](./0077-controlled-agentic-debugging.md#normal-session-authorisation-2026-12-22)). macOS stays off.
- Amends [ADR 0012](./0012-process-supervision.md) and [ADR 0077](./0077-controlled-agentic-debugging.md). Uses register entry E-02 of [ADR 0064](./0064-unsafe-rust-exception-policy.md) within its approved scope and asked for no new `unsafe` exception; a narrow Linux `close_range` exception for descriptor sanitisation is proposed separately ([acceptance](#acceptance-2026-12-21)).
- Ledger: [AG-012](../roadmap/agentic-operation-validation.md#ag-012).

:::warning[Not a sandbox]

Everything here is about **lifetime and resource use**: agent-owned processes end when they should and cannot use unbounded memory, processes or CPU where the platform can enforce it. It does not isolate what those processes can read, write or reach. Process supervision and resource limits are never described as a security sandbox.

:::

## Context

AG-011 left these gaps for agent-owned processes (debug adapters and the programs they launch; agent tasks stay out; agent test runs, since AG-013, and agent profile captures and compiler listings, since AG-014, start contained the same way):

| Gap | Today |
|---|---|
| Linux and macOS: Sorite crashes or is killed | The agent's process group is tied to nothing: an adapter and its debuggee keep running |
| Linux and macOS: a descendant leaves the process group (`setsid`, double fork) | Not tracked; survives every cleanup |
| Windows: a child starts a grandchild before job assignment | The grandchild escapes the kill-on-close job (E-02 not implemented) |
| All platforms: CPU, memory, process count | No limit |

## Decision

### 1. A supervisor process per agent-held tree (Linux, macOS)

Sorite does not start an agent-held adapter itself. It starts a small **supervisor process**, and the supervisor starts the adapter. The supervisor is Sorite's own executable started again with a hidden first argument (`sorite --process-supervisor`), handled before any window, allocator or session code runs; no new binary is packaged.

```mermaid
flowchart LR
  S[Sorite] -- control socket --> V[Supervisor<br/>subreaper on Linux]
  V --> A[Debug adapter]
  A --> D[Debuggee]
  A -. setsid / double fork .-> E[Escaped descendant]
  E -. reparented on Linux .-> V
  S -- adapter stdio, passed once over the socket --> A
```

- **Why a process.** Only a process that outlives Sorite can clean up after Sorite dies. A parent-death signal set in each child would need `pre_exec` (`unsafe`), covers only the direct child and follows the spawning thread.
- **Why one per tree.** Everything the supervisor inherits belongs to one tree, so an orphan is never attributed to the wrong tree, and a tree the person takes over is released on its own. The count is bounded by the global limit of one live agent-owned debug session (D9) and, from AG-013, the agent concurrency limits.
- **Lazy.** Started with the first agent-held tree and gone with it; nothing at start-up and nothing at all while AI is off.
- **Direct transport.** The supervisor spawns the adapter with pipes and passes Sorite's ends once over the control socket (`SCM_RIGHTS`); DAP traffic then flows between Sorite and the adapter without the supervisor.
- **Bounded protocol.** Length-prefixed, versioned messages of at most 64 KiB; at most 16 commands outstanding; every command carries the tree id and Sorite's generation for it, and the supervisor refuses older generations.
- **Safe Rust.** `std` spawns; `rustix` (already used) gives `set_child_subreaper`, `set_parent_process_death_signal`, `getppid`, `waitid`, `waitpid`, `kill_process`, `kill_process_group`, `fcntl_dupfd_cloexec`, `dup2_stdin`, `sendmsg`/`recvmsg` with ancillary descriptors and `prlimit`, all safe functions. One new dependency: `signal-hook` (its safe self-pipe API; its registry crate, `signal-hook-registry`, is already in the lockfile), for handling signals in the cleanup loop (section 2). No new `unsafe` in Sorite.

### 2. Linux

**Descriptors never leak.** The supervisor's stdin is its end of the socket pair. Before anything else it moves the socket to a new close-on-exec descriptor (`fcntl_dupfd_cloexec`) and puts `/dev/null` on stdin, stdout and stderr (`dup2_stdin` and friends), so no process it starts can inherit the socket. Descriptors it receives are received with `MSG_CMSG_CLOEXEC`; the adapter-side pipe ends it creates are closed in the supervisor as soon as they are sent. In Sorite, `std` creates the socket pair close-on-exec, so no other child of Sorite (a language server, a task) holds Sorite's end and delays end-of-file. A test reads `/proc/<pid>/fd` of every descendant of a forking adapter and of Sorite's other children and fails if the socket's inode appears.

**Sorite dies.** Primary: the control socket reads end-of-file. Secondary: the supervisor sets its own parent-death signal to `SIGTERM` at start, then compares `getppid()` with the parent Sorite named in its first message and runs cleanup if they differ (Sorite died before the call). Sorite spawns supervisors from one long-lived thread, because the signal follows the spawning thread. `SIGTERM`, `SIGINT` and `SIGHUP` are **caught** through `signal-hook`'s self-pipe, never left to their default action: the handler only writes a byte; the main loop, which already waits on the socket and the pipe with `poll`, runs the cleanup path and exits. `SIGKILL` of the supervisor cannot be caught and is covered under *supervisor failure*.

**Cleanup is iterative.** The supervisor is a child subreaper, so descendants that leave the group by `setsid` or double fork are reparented to it when their parent dies.

1. `SIGTERM` to the tree's process group (when the cleanup is graceful), wait the grace, then `SIGKILL` to the group.
2. Repeat until it has no children or a bound is reached (50 rounds or 5 s): list its children (every `/proc/<pid>/status` whose `PPid` is the supervisor), `SIGKILL` each, reap whatever has exited with `waitpid(WNOHANG)`. Killing a child reparents that child's children to the supervisor, so the next round finds them; children that appear during a round are found in the next.
3. Every signalled process is the supervisor's own child and not yet reaped, so its pid cannot have been reused. Nothing is signalled by a pid read from anywhere else.
4. If the bound is reached (a fork storm faster than the loop), the remaining pids, with start times, are reported as residual (below). With a verified cgroup (section 5) the supervisor writes `1` to `cgroup.kill` first, which the kernel applies to every member including new forks, so the loop only reaps.

**Kernel-backed cleanup independent of the supervisor.** When the tree runs in a verified cgroup (section 5), the cgroup outlives both processes: Sorite (on supervisor failure) or the next Sorite (after both died) writes `cgroup.kill` in that scope and confirms `cgroup.procs` is empty. Without a verified cgroup no such path exists, and that is reported.

**Health, failure and residual resources.**

| Event | Detection | Bound | Response |
|---|---|---|---|
| Supervisor exits or crashes | Sorite is its parent: the monitor thread's `waitid` returns; the socket reads end-of-file | Immediate | End the agent session (`EndReason::Containment`); kernel cleanup if a verified cgroup exists; otherwise residual report |
| Supervisor hangs | Every command needs an acknowledgement within 2 s; no heartbeat polling | 2 s per command | Sorite kills the supervisor (its own unreaped child), then as above |
| Cleanup bound reached | Supervisor reports it | 5 s | Residual report |

A **residual record** is written to the cache folder when a tree starts (supervisor pid and start time, root pid and start time, cgroup path if verified) and removed when cleanup confirms the tree is gone. Records that remain (after a failure, or found when AI is next turned on or the next agent tree starts; never at application start while AI is off) are shown in the Agents view as *processes that may still be running*, with pids and start times. Records with a verified cgroup are cleaned through `cgroup.kill` and then cleared. New agent debugging is refused while an unconfirmed record exists, until it is confirmed gone or the person dismisses it.

### 3. macOS (no complete containment)

| Concern | Mechanism | Guarantee |
|---|---|---|
| Sorite dies | The control socket reads end-of-file; caught signals and the descriptor rules as on Linux | Cleanup runs while the supervisor lives |
| Descendants in the group | Process group signals | Complete for processes still in the group |
| Descendants that leave the group | Walked with `proc_listchildpids` (approved read-only under E-06) every 500 ms while the tree lives, remembering each pid with its start time; on cleanup each remembered process is re-checked by start time and signalled | **Not complete** |
| Supervisor fails | As on Linux, without any kernel-backed path | Residual report only |

Stated races, not closed:

- **Missed descendants.** A process that forks, leaves the group and has its parent exit between two walks is reparented to `launchd` and is never seen. macOS has no subreaper.
- **Check-to-signal.** Between the start-time check and the signal, a remembered process can exit and its pid be reused; the window is microseconds, and macOS has no pidfd to close it.

So macOS provides **crash cleanup of the group and best-effort cleanup of escaped descendants**, never complete process-tree containment. **Agentic debugging in normal sessions stays unavailable on macOS** until its adapter policy and its containment are accepted separately by the owner; tests continue to run there.

### 4. Windows: E-02 for every supervised spawn

No supervisor process: a kill-on-close job is kernel supervision and closes when Sorite exits for any reason (crash and forced termination included).

- **Scope (approved for implementation 2026-12-19):** every process `ide-process` spawns uses the E-02 suspended start: `CREATE_SUSPENDED` added to the caller's flags (`CREATE_NO_WINDOW` preserved), assignment to the job, the single thread found with `CreateToolhelp32Snapshot`/`Thread32First`/`Thread32Next` and checked to belong to the child's pid and be its only thread, `OpenThread(THREAD_SUSPEND_RESUME)`, `ResumeThread` required to return 1, `CloseHandle`. Only these register operations, in `ide-sys`, behind `spawn_in_job(&mut Command) -> io::Result<(Child, Job)>`. *Implemented 2026-12-19 in a crate of its own, `ide-sys-job` (so the approved E-06 code in `ide-sys` stays usable while E-02 may not be depended on), as `spawn_suspended(&mut Command, flags, assign)`: the job is created and assigned by `ide-process` with `win32job` in `assign`. Same operations; see the register page.*
- **Failure cleanup:** any failure before resume kills the suspended child, which has executed nothing of its own, and returns the error.
- **Agent launches fail closed.** An agent-held launch requires the E-02 path: if it is not built in, or fails at run time, the launch is refused with the reason, and **never falls back to spawn-then-assign**. Person launches use the E-02 path when it is built in; the register's compiled spawn-then-assign fallback remains for builds without it, and is never chosen at run time after an E-02 failure.
- **Approval stays with ADR 0064:** E-02 becomes *Approved* only after implementation, the UP-004 validation list (thread identity, flag preservation, suspension counts, nested jobs, failure cleanup, parent dying during creation), an independent soundness review and the owner's final approval. *All met; the owner approved E-02 on 2026-12-19, and every Windows spawn now uses it. Agentic debugging stays test-build only until AG-012 is accepted.*
- **Nested jobs:** jobs nest on Windows 8 and later; tests run inside the GitHub runner's job and inside an explicit outer job. The job never sets `JOB_OBJECT_LIMIT_BREAKAWAY_OK` or `SILENT_BREAKAWAY_OK`.
- **Residuals recorded:** (1) if Sorite is killed or crashes between process creation and job assignment (a normal end waits for starts in progress since 2026-12-29, [why](../roadmap/phase-4h-validation.md#p4h-014-paused)), the suspended child stays until it is killed or the session ends; it executes nothing, is not recorded, and a test covers the window (stable `std` cannot set `PROC_THREAD_ATTRIBUTE_JOB_LIST`, which would close it). (2) Terminals spawned by `portable-pty` keep the start window, as the register records. (3) A descendant that another job lets break away is outside the job. (4) A process of the same user that deliberately resumes the child before its assignment lets it run outside the job: Sorite sees the suspend count of 0, stops the child and says containment may have been bypassed, but a grandchild started in that instant survives, unrecorded. The guarantee holds against the child itself and against processes that do not interfere; this is not a sandbox. (5) If a same-user process terminates the suspended thread between the snapshot and `OpenThread`, its id can be reused by an unrelated thread, which would then be resumed once; the child itself exits and nothing escapes. Binding the handle to the child (`GetProcessIdOfThread`) would close it but is not a registered operation (independent review 2026-12-19, P2-1).
- **No residual record on Windows.** Sorite's crash or forced termination closes the job, which kills every member, so there is nothing for a later Sorite to recover; the one gap is residual (1).
- **Budget and limits (Windows, as implemented).** Without a supervisor process, Sorite reserves the holder's share before the start, restricts the job's affinity before the child runs, and samples the job at the configured interval itself: memory as the sum of the members' private commit (read through E-06 handles, counted only for pids still in the job after opening), processes as the job's active count, CPU time from the job's accounting.

### 5. Limits

**Budgets.** Provisional defaults: **4 GiB memory, 64 processes, 2 CPU cores, 30 minutes of CPU time**. The **effective** budget is the smaller of the configured value and a machine share: memory at most a quarter of physical memory, cores at most half the logical processors (at least one). The person may set them in settings (`[ai.agent.limits]`: `memory_mib`, `processes`, `cpu_cores`, `cpu_minutes`), clamped to hard maxima (memory: half of physical memory; processes: 512; cores: all; CPU time: 8 hours); a setting can tighten or loosen, never remove a limit. **Budgets are aggregate across every concurrent agent session**: one pool for all agent-held trees, not a pool each.

**Every limit is shown with its tier, per platform and per machine:**

- *Kernel-enforced*: the operating system refuses or stops the excess; verified by reading the effective value back.
- *Monitored*: Sorite samples usage at the configured interval (default 1 s) and stops the trees when it sees the pool exceeded. This is best-effort detection at the sampling interval, not an enforcement deadline: usage can overshoot between samples, and a short burst can be missed entirely.
- *Unavailable*: shown as such, never implied.

| Limit | Linux | macOS | Windows |
|---|---|---|---|
| Memory | Kernel: cgroup v2 `memory.max` on the tree's scope, with `memory.swap.max` 0 where the kernel accounts swap (otherwise a tree over its limit is swapped out rather than stopped; the note says when swap is not limited), when verified (below); else monitored (resident memory from `/proc`) | Monitored (E-06) | Monitored (sum of the job members' private commit, E-06). Kernel job memory limit: **unavailable** (the safe `win32job` API does not expose it; upstream preferred, or a separate exception) |
| Processes | Kernel: `pids.max`, when verified; else monitored (descendant count) | Monitored (descendant count; misses escaped descendants, section 3) | Monitored (job process list). Kernel active-process limit: **unavailable** (as memory) |
| CPU rate (cores) | Kernel: `cpu.max` quota, when verified; else **unavailable** | **Unavailable** | **Unavailable** as a quota. Job affinity to the effective number of cores is applied and reported as *CPU placement*, which restricts which processors run the tree, not how much time it gets |
| CPU time, aggregate | Kernel accounting, monitored total: `cpu.stat` `usage_usec` (includes exited processes), when verified; else `/proc` live times plus the supervisor's `cutime`/`cstime` from `/proc/self/stat` (descendants it reaped, with what they reaped); a process reaped by an ancestor that is itself never reaped is lost (stated) | Monitored: live times (E-06) plus each process's last sample before it exited; up to 1 s per exited process and escaped descendants are lost (stated) | Monitored: job accounting `TotalUserTime` and `TotalKernelTime`, which include every process that ever ran in the job |
| Core dumps | `RLIMIT_CORE` soft 0 | `RLIMIT_CORE` soft 0 | Not applicable |

**Aggregate and per tree.** The pool is enforced in two layers. Sorite monitors the aggregate over all agent trees on every platform. On Linux each tree's supervisor also runs in its own transient scope whose kernel limits equal the pool's remaining share when the tree starts; with the global limit of one live agent-owned debug session (D9) the per-tree cap and the pool coincide today. A per-tree scope (not one shared slice limit) is what lets a transferred tree have its limits lifted (section 7) without lifting them for other agent trees.

**Verified cgroups only.** The scope is created with `systemd-run --user --scope --slice=sorite-agents.slice -p MemoryMax=… -p TasksMax=… -p CPUQuota=… -- sorite --process-supervisor` (a plain process start). Success of that command is not trusted: the supervisor reads `/proc/self/cgroup`, checks it is in the expected scope, checks the scope's `cgroup.controllers` lists `memory`, `pids` and `cpu`, and reads back its `memory.max`, `pids.max` and `cpu.max`. Only values read back as requested are reported as kernel-enforced; anything else falls back to monitored or unavailable, and the reason is shown.

No priority or `nice` change is applied on Linux or macOS: raising priority again needs privileges, so it could not be lifted at takeover.

### 6. One cleanup path

| Trigger | What happens |
|---|---|
| Completion, cancellation, expiry, permission revocation, AI turned off | `agent_cleanup` (AG-011) ends DAP politely, then `Terminate(tree, generation, grace)`: section 2 cleanup (Linux, macOS) or job close (Windows) |
| Adapter crash | The supervisor sees its root exit, runs cleanup, reports, exits; the existing adapter-crash path ends the session |
| Sorite crash or forced termination | End-of-file or caught parent-death signal (Linux), end-of-file (macOS), job close (Windows) |
| Supervisor failure or hang | Section 2 health table |
| Limit exceeded | Monitored: Sorite stops the trees through this path and ends the sessions with `EndReason::Limit(kind)`. Kernel: the kernel acts (for example the OOM killer inside the cgroup); the supervisor reports it |

### 7. Takeover

**What can be lifted after start, and what remains:**

| Limit | Liftable? | How, and what may remain |
|---|---|---|
| cgroup memory, processes, CPU quota | Yes | `systemctl --user set-property <scope> MemoryMax=infinity TasksMax=infinity CPUQuota=` (runtime only), then read back; reported if the read-back differs |
| Monitored limits | Yes | Monitoring stops for the tree |
| `RLIMIT_CORE`, soft only | Yes, mostly | Only soft values are lowered (hard limits untouched), so the supervisor can raise them again with `prlimit` on each live process of the tree, repeated until no new process appears; a process created during the transfer may keep the lowered soft limit and is reported |
| Windows job affinity | To verify | Cleared with `set_extended_limit_info` (kill-on-close kept); whether running processes return to all processors is verified in implementation, and reported as remaining if they do not |
| Kill-on-close (Windows) | No | Kept; it matches person-owned processes, which are in kill-on-close jobs too |

The takeover result lists every limit that remains on the transferred session.

**One transfer protocol across debugger, supervisor and run records:**

```mermaid
sequenceDiagram
  participant P as Person
  participant C as Sorite core
  participant V as Supervisor (Linux, macOS)
  P->>C: Take over
  C->>C: 1. generation G to G+1: agent operations of G refused
  C->>C: 2. reconcile debugger state (AG-007, AG-010)
  C->>V: 3. Transfer(tree, G+1)
  V->>V: lift limits, mark released-on-exit
  V-->>C: 4. Ack(G+1, remaining limits)
  C->>C: 5. one owner-thread step: debug session holder, run record holder (F9), cleanup ownership = person
  C-->>P: 6. control, with remaining limits
```

| Failure at | Result |
|---|---|
| Sorite dies before 3 | Supervisor still agent mode: kills the tree. The person never had control |
| Sorite dies after 3, before 5 | Supervisor released the tree if it acted on 3, otherwise kills it. Either way the person never had control; recorded in the residual record |
| Supervisor dies or no acknowledgement within 2 s | Takeover fails with the reason; the session ends as containment failure; residual handling as section 2 |
| Cleanup racing takeover | Cleanup carries generation G and is refused after step 1; step 1 is refused if cleanup already started |
| Any command after 5 with generation G | Refused and logged |

On Windows steps 3 and 4 are the job limit change and its read-back. Tests inject a crash or delay at every numbered boundary (test-build fault hooks).

### 8. Costs and AI off

- Nothing created at start-up, nothing while AI is off or no agent tree is live; residual records are read only when AI is turned on or an agent tree starts.
- Advisory budgets, verified on implementation and recorded with environment, never a CI gate: supervisor resident memory under 4 MiB, start under 20 ms, monitoring under 1% of one core while a tree lives.

### 9. AG-011 findings F7 and F9 (kept)

- **F7:** agent requests carry the endpoint the AI host resolved for that request; `evaluate` compares provider, model and endpoint with the charter on every call and ends the session on a mismatch. The route-change hook stays as the early path.
- **F9:** takeover step 5 moves the run record to the person in the same step and generation as the debug session; `rerun_last` stops only runs of the same holder.

### 10. Not changed

The adapter-specific, fail-closed inspection policy stays exactly as accepted at AG-011: no new adapter versions, operation classes, expression evaluation, attach, sensitive memory reads or runtime modification. Agent debugger access stays test-build only until the final AG-012 acceptance; Stage C is not started.

## Alternatives considered

- **Parent-death signal per child via `pre_exec`.** Needs `unsafe`, covers the direct child only, follows the spawning thread. Rejected.
- **One shared supervisor.** Orphans cannot be attributed to a tree, so releasing one tree while killing another is guesswork. Rejected.
- **Sorite as subreaper, no supervisor.** Nothing survives Sorite to clean up after a crash. Rejected.
- **Handling signals with a hand-written handler.** Needs `unsafe` registration. Rejected for `signal-hook`'s safe API.
- **Kernel job memory, process and CPU-rate limits on Windows now.** Need `SetInformationJobObject` classes `win32job` does not wrap: new `unsafe`. Not proposed.
- **Containers or sandboxes.** Isolation is a different goal with much larger scope. Out of scope.

## Consequences

- Linux: crash cleanup and escaped-descendant cleanup while the supervisor lives; kernel-backed cleanup independent of the supervisor where a verified cgroup exists.
- macOS: crash cleanup of the group, best-effort for escaped descendants, two stated races; no normal-session agentic debugging until separately accepted.
- Windows: start window closed for every supervised spawn once E-02 is approved; agent launches fail closed without it.
- Limits are honest per platform and machine; several are unavailable and say so.
- One extra process per live agent tree on Linux and macOS; a versioned protocol; one new dependency (`signal-hook`).

## Validation (on implementation)

Adversarial lifecycle tests on all three systems in the extended tier: Sorite killed (`SIGKILL`, Windows termination) during launch, while stopped and while the debuggee forks; supervisor killed and hung; descendants that double-fork, `setsid`, fork in a loop past the process limit, allocate past the memory limit, spin on CPU, and exit after using CPU (aggregate accounting); descriptor-leak checks; cancellation, expiry, revocation and AI off during each; crash or delay at every transfer boundary; late commands after takeover; pid reuse pressure; nested Windows job; the E-02 validation list; cgroup verification when placement fails or a controller is missing; residual records after each failure. Plus the overhead budgets and the AI-off baseline.

## Owner review (2026-12-19) {#owner-review-2026-12-19}

Revision 1 was approved in direction, including E-02 for every supervised Windows spawn, with these amendments, all applied above: Linux parent-death signal through cleanup, no descriptor leaks, iterative subreaper cleanup, bounded health detection with recovery and residual reporting, kernel-backed cleanup independent of the supervisor (section 2); macOS guarantees corrected, both races documented, no claim of complete containment, normal-session agentic debugging unavailable on macOS until separately accepted (section 3); E-02 under ADR 0064 and UP-004 with fail-closed agent launches and no silent downgrade, residual window and `portable-pty` recorded (section 4); machine-aware, configurable, aggregate budgets with tiers, affinity distinct from quota, CPU of exited descendants, verified cgroup placement, not a sandbox (section 5); liftable versus remaining limits and one consistent transfer protocol tested at every boundary (section 7); F7 and F9 kept (section 9); lazy architecture, safe Rust, bounded protocol, direct transport, AI-off guarantees and advisory budgets kept, no new `unsafe` exception (sections 1 and 8).

## Implementation approval (2026-12-19) {#implementation-approval-2026-12-19}

Revision 2 was approved for implementation, including E-02 for every supervised Windows spawn and the `signal-hook` dependency (subject to the dependency review). The owner's implementation corrections, and how the implementation meets them:

| Requirement | Implementation |
|---|---|
| `cgroup.kill` cannot kill the supervisor that completes and verifies cleanup | The scope is started with `Delegate=yes`. Inside it the supervisor creates two child cgroups, `supervisor` and `workload`, moves itself into `supervisor`, enables `memory pids cpu` in the scope's `cgroup.subtree_control` and sets the limits on `workload` only. To start the adapter it moves itself into `workload`, spawns, and moves itself back, so the adapter is born inside `workload` and never runs outside it. `cgroup.kill` is written to `workload` only; the supervisor survives it, confirms `workload/cgroup.procs` is empty recursively and reports. Limits count only the workload, never the supervisor |
| Verify placement, controller limits, cleanup permissions, recursive emptiness, the `systemd-run` path, parent identity and descriptor transport | Before a tree is reported kernel-enforced the supervisor checks: `/proc/self/cgroup` names the expected scope (and later `supervisor`); the adapter's `/proc/<pid>/cgroup` names `workload`; `cgroup.controllers` of `workload` lists the three controllers; `memory.max`, `pids.max` and `cpu.max` read back as written; `cgroup.kill` and `cgroup.procs` of `workload` are writable by it; emptiness is checked over `workload` and every descendant cgroup. `systemd-run` is resolved to an absolute path from the fixed system directories, never from `PATH`, and its exit status and the read-back must both succeed. Parent identity: the first message names Sorite's pid and start time, which the supervisor compares with `getppid()` and `/proc/<ppid>/stat` (systemd-run's `--scope` keeps the process as Sorite's descendant; if it does not, containment falls back to monitored). Descriptor transport: the received descriptors must be pipes (checked with `fstat`), and a handshake byte crosses each before the adapter is reported started. Descriptors Sorite itself inherited without close-on-exec (from a launcher, terminal or CI runner) would reach the tree, and closing a descriptor by number needs `unsafe` that is not registered, so on Linux the supervisor first marks every descriptor from 3 up close-on-exec (register entry E-07, `close_range` with `CLOSE_RANGE_CLOEXEC`, approved for implementation 2026-12-21), then verifies the table from `/proc/self` before every start: clean starts, descriptors still present or a table it cannot verify refuse the start with the reason (found by the kernel cgroup CI job, 2026-12-19; macOS does not check: residual) Any failed check: monitored or unavailable, with the reason |
| Residual records: verified ownership and unique identities; never touch another live Sorite's processes, a transferred tree or a reused cgroup; takeover and cleanup state persisted | Each record is a file named by a random 128-bit tree id; the scope is named after the same id, so no two trees share a cgroup name. The owning Sorite holds an exclusive file lock on its record for the tree's lifetime; another instance that cannot take the lock treats the record as live and never acts on it. A record stores the owner's pid and start time, the scope path and the `workload` cgroup's inode number, and a state: `agent(generation)`, `transferring(generation)`, `transferred` or `cleaning`. The state is written (temporary file and rename) before each step it describes. Recovery acts only on an unlocked record in state `agent` or `cleaning` whose cgroup still exists with the recorded inode; `transferring` and `transferred` are never cleaned, only reported. Records without a verified cgroup are only reported: nothing is ever signalled by a pid read from a record |
| Aggregate reservations cannot be oversubscribed by concurrent launches | A launch reserves its share from one pool guarded by a single lock before any process is spawned, and the reservation is released only after cleanup is confirmed (or the record is marked transferred). Two launches that together exceed the pool: the second is refused with the remaining budget. On Linux the `sorite-agents.slice` limits are also set to the machine share, so concurrent Sorite instances cannot oversubscribe the machine in kernel-enforced mode; without a verified slice the pool is per instance, and that is stated |
| Monitored limits described as best effort | Section 5 wording: best-effort detection at the configured sampling interval, no deadline |
| Platform-supported limit restoration; inherited limits that cannot be lifted reported | Linux: the supervisor writes `max` to `memory.max`, `memory.swap.max`, `pids.max` and `cpu.max` of `workload` (its delegated cgroup) and reads them back; soft `RLIMIT_CORE` is restored with `prlimit` to the value Sorite started with, never above the hard limit. Windows: `clear_limits` and read-back through `win32job`. Limits the tree inherited from Sorite itself (rlimits lower than the system default, a cgroup Sorite already runs in) are not Sorite's to lift and are listed in the takeover result as remaining |
| Generation invalidation stops stale cleanup, including commands in flight | The supervisor is the authority: it holds the current generation and mode, and processes commands one at a time in its single loop. `Transfer(G+1)` changes both in one step; any command carrying `G` that arrives later, including one already sent before takeover, is refused and reported. Sorite also checks the generation before it sends. The kernel recovery path checks the record state under its lock (above), so it cannot kill a tree in `transferring` or `transferred` |

No material architectural change and no new `unsafe` exception were needed for these. Agentic debugging stays test-build only; Stage C is not started; adapter capabilities are unchanged.

## Acceptance (2026-12-21) {#acceptance-2026-12-21}

The owner accepted the AG-012 containment implementation and this ADR, including the recorded platform limitations (macOS best effort with no kernel limits; Windows kernel memory, process and CPU-rate limits unavailable; the residuals listed above) and the provisional budgets (4 GiB, 64 processes, 2 cores, 30 CPU minutes, machine-aware). Extended CI run 50525898476 on `77fee971` is the confirming automated evidence, with the kernel tier verified on a real systemd Linux ([ledger](../roadmap/agentic-operation-validation.md#ag-012-kernel)).

What acceptance does and does not cover:

| Accepted | Not authorised by this acceptance |
|---|---|
| Containment of agent-held process trees: supervisor, cgroups, E-02 job objects, limits, cleanup, transfer, residual records | Agentic debugging in normal sessions on any platform (stays test-build only) |
| The limitations and provisional budgets as recorded | macOS normal-session agentic debugging (stays off) |
| Inherited descriptors refused, fail closed (Linux) | Stage C (stays separately gated) |

**Normal sessions (2026-12-22).** Authorised on Linux and Windows after E-07 was approved; macOS normal-session agentic debugging stays off ([ADR 0077](./0077-controlled-agentic-debugging.md#normal-session-authorisation-2026-12-22)).

Next: a narrow Linux `close_range` exception under [ADR 0064](./0064-unsafe-rust-exception-policy.md), [E-07](../development/unsafe-exceptions.md#e-07), to sanitise inherited descriptors in the supervisor instead of refusing the tree. It was approved on 2026-12-22 after validation, independent review and extended CI. The verification before each start still refuses the tree when sanitisation fails or anything inherited remains. Once descriptor handling is resolved and verified, the owner decides separately on normal-session agentic debugging and Stage C. Adapter restrictions, resource limits, ownership controls, AI-off guarantees and the outstanding platform limitations are unchanged.
