---
title: Resource monitor
description: How Sorite reports what it and its processes use, and how the controls reach their owners.
---

# Resource monitor

The resource monitor shows what Sorite and every process it started use, who owns each process, and offers the owner's controls: restart or unload a language service, cancel a task or package operation, stop a debug session, close a terminal. It is a diagnostic tool for people and the starting point for Sorite's own performance work ([ADR 0087](../adr/0087-resource-monitor.md), Phase 3 030).

It samples **only while its view is shown**, unless the person turns on `resources.sample_when_hidden`. The Extensions view also runs the same sampler while it shows an extension's processes ([design](./platform/extension-management.md#resources-implementation)).

## How a sample is made

```mermaid
sequenceDiagram
    participant F as Frontend
    participant C as Core (owner thread)
    participant S as Sampler thread
    F->>C: set_resource_monitor_visible(true)
    C->>S: start; request with the owners' processes
    S->>S: read the process tree, attribute, measure own cost
    S-->>C: snapshot (wakes the owner thread)
    C-->>F: Invalidation::Resources
    C->>S: next request, not before 2 s
    F->>C: set_resource_monitor_visible(false)
    C->>S: stop (the thread ends)
```

1. On each turn the core collects the roots of the process trees it knows, from the owners' own records: the language services' statuses, every supervisor's live processes with their owner and operation (tasks, debug adapters, dependency and package commands, version control, artifact tools, requirement checks, toolchain probes), and the terminals' shells.
2. The sampler thread reads the tree below the Sorite process (at most 512 processes) and gives each process to the **nearest ancestor an owner knows**. A build's compilers count with the task, a debuggee with its debug session, a shell's commands with its terminal.
3. A child that no owner claims is still shown, as its own row under "Other processes" (for example the WebView's helper processes).
4. Work inside the Sorite process (extensions, version control status, AI, toolchain downloads) is listed from the counters the registries already keep. Its CPU and memory are part of the Sorite row and are not split further.

## What the numbers mean

Each platform reports its own memory measures, named for what they are. A sample lists the measures it has (`ProcessSnapshot::measures`), and frontends show those columns, so nothing on Windows or macOS is labelled PSS.

| Measure | Platform | Meaning | Summed? |
|---|---|---|---|
| PSS | Linux | Proportional set: shared pages divided among the processes sharing them | Yes: rows add up to the total |
| Private | Linux | Pages only this process maps | Yes |
| RSS | Linux, macOS | Resident set: every page in memory, shared ones in each process | **No**: one process only |
| Private commit | Windows | Memory only this process can use, resident or paged out ("private bytes") | Yes |
| Working set | Windows | Resident pages, shared ones in each process | **No**: one process only |
| Footprint | macOS | Memory macOS charges to the process (Activity Monitor's "Memory") | **No**: one process only |
| CPU | all | Percent of one CPU since the previous sample | Yes; none on the first sample |
| Threads | Linux, macOS | Threads of the row's processes | Yes |

A measure the system does not give is **unavailable**, never zero. If any process of a row lacks it, the row's sum is unavailable too, because a partial sum would read as the whole; the same holds for totals. A pid reused by a new process is told apart by its start time (Windows: by the supervised tree's serial number). Each sample also lists, in words, what it could not measure.

Each sample also says what it cost: its wall time, the sampler thread's CPU time and the processes it read. Disk use of the managed toolchains and the download cache is read on the first sample and then every 15 samples, visiting at most 100,000 entries.

## Controls go through owners

Every action names an owner operation, never a process id. The owner checks that the thing still exists and refuses otherwise ("that task is no longer running").

| Row | Actions | Owner call |
|---|---|---|
| Language service | Restart, Unload | the service manager's restart; stop, detaching its documents (it starts again when a file needs it) |
| Task (build, test, run) | Cancel | task cancellation, which stops the whole tree |
| Debug session | Stop | the debug session's stop |
| Terminal | Close | closing the terminal |
| Package operation | Cancel | package-operation cancellation |

Version control, dependency reads, artifact tools, requirement checks and toolchain probes are short and cancelled by their own owners, so their rows have no actions.

A language service that crashes or fails raises a notification that opens the Resources view.

## The native window

The native workbench's **Resources** tool window (right dock, hidden until opened from **View > Resources**) draws `ide_workbench::model::resource_monitor` over this API:

- It tells the core when it shows or hides, and reads the view only after `Invalidation::Resources` or one of its own actions, so a hidden window reads and samples nothing (test `the_resources_window_samples_only_while_shown`).
- Rows are grouped by owner kind. Each row shows its name with the owner's controls at the right, and CPU, PSS, private memory, RSS (one-process rows only) and threads underneath; a missing figure reads *unavailable*. The arrow unfolds the owner's facts.
- **Refresh** samples now; **Sample while hidden** sets `resources.sample_when_hidden`. A refused control shows the owner's reason.
- The last line under the rows is the monitor's own cost: the last sample's wall time, the processes it read, the samples taken and the sampler's CPU time.

## A program over time {#programs}

The window's **Your programs** section shows each task and debug session over time (P4-037A, part 1). It adds no sampler, thread or timer: `ide_core::program_history` keeps figures from the samples above.

- **Whose processes.** A sample's row for a task or debug session names its members (`ResourceRow::members`), found by the ownership rule above. Two figures are kept for each sample: every member, and only those below the process Sorite started. A task shows the first. A debug session shows the second, because the process Sorite started is the debug adapter.
- **What cannot be told apart is said.** Windows gives a tree's CPU as one number, so a debug session's CPU is labelled as including the debugger. macOS footprints do not add up, so there is a memory chart only while the program is one process. A program the debugger only attached to is not below the adapter and is not measured.
- **Unknown is a gap.** A figure is missing when any process lacks it. A pause of more than two and a half sampling intervals breaks the line instead of joining it.
- **Bounds.** 900 points a program (30 minutes), after which the oldest go and the window says so; the highest values are kept. Eight ended programs and 8 MiB together, ended ones going first. Histories live in memory only, for the session.
- When a program ends, its last figures stay and nothing reads its processes again.

## What a program was started with {#launch-record}

`ide_core::launch_record` keeps one `LaunchRecord` per task run and debug session, made from the finished launch plan (`ProcessSpec`, or the debugger's `LaunchPlan`) just before the process starts. Nothing rebuilds it later, and no process is asked for its environment.

- **Safe when made.** A secret's value is not in the record, so no reader can reveal one. Variables marked secret, variables named like one, passwords in addresses and the argument after an option such as `--password` are left out; a secret's value is masked wherever else it appears. A secret that nothing marks and that looks like ordinary text cannot be recognised.
- **Sources.** The run's own variables, the project's, the resolved tools' (`PATH`, `JAVA_HOME`), the provider's command and what Sorite passes on from its own environment, which already lacks variables named like secrets.
- **Debug sessions** list only what Sorite asked for: the adapter adds its own environment, which is not known here. A session another one started shows that one's record; an attached program has none.
- **Bounds.** 512 variables, 512 arguments and 2,048 characters each; what was left out is counted. A record lives as long as its run or session is listed, in memory only. It is in no log, export, AI context or clipboard action.
- **Stop** goes through the owner's own action; **Run Again** starts the same task with its present configuration, with the usual checks.

## API

- `Ide::task_launch(run)`, `Ide::debug_launch(session)`: the launch record.
- `Ide::program_histories()` and `Ide::clear_ended_programs()`.
- `Ide::set_resource_monitor_visible(bool)`: the frontend says whether the view is shown.
- `Ide::resource_view()`: sampling state, the last sample and the in-process rows.
- `Ide::refresh_resources()`: sample now.
- `Ide::resource_action(&ResourceAction)`: carry out a row's action.
- `Ide::set_resource_sampling_when_hidden(bool)`, or the `resources.sample_when_hidden` setting.
- `Ide::resource_summary()`: the latest totals for a compact display such as a status-bar memory figure. It is `None` unless the monitor is already sampling, and never samples for its caller: the monitor is the only sampler.
- View `resources` in the presentation registry, right side, hidden until opened ([unified UI](../roadmap/unified-ui.md), U11).

## Platforms

| Platform | Processes | CPU | Memory |
|---|---|---|---|
| Linux | Every process below Sorite, from `/proc` | Per process | PSS, private, RSS |
| Windows | Each supervised tree, from the job object `ide-process` already holds | Sorite's own; per tree (every process ever in the job, ended ones too), never also per member | Private commit and working set of Sorite and of every current member of each tree |
| macOS | Every process below Sorite, walked from Sorite's children | Per process | Footprint, RSS |

Windows and macOS figures come from `ide-sys`, unsafe exception E-06 ([register](../development/unsafe-exceptions.md#e-06-read-only-process-accounting-ide-sys)), approved 2026-12-16 with integration conditions:

- **Windows:** a member's memory is read only if, after its handle is opened, the job still lists it (the handle pins the pid, so a reused pid that left the job is dropped and reported). CPU stays the job's total on the tree's row; member rows carry no CPU, so nothing is counted twice. Terminals are still not measured, because their shells are not in a job.
- **macOS:** a child counts only if, when read, its parent is still the process that listed it and it started no earlier than that parent; anything else is reported as changed, never counted. The reader also checks the start time before and after its figures. An unreadable child list or process makes the result incomplete, said in words.
- Both: at most the monitor's process limit, sampling only while the view is open (or `resources.sample_when_hidden` is on), and no handle or pointer leaves `ide-sys`.

### Detached build daemons

Build servers outlive the command that started them. Observed on Linux: the Gradle daemon starts its own session, and the Roslyn compiler server is reparented to init when its build ends; the MSBuild node and Kotlin daemons detach the same way by design, and macOS behaves like Linux here (not yet observed). They leave Sorite's tree, so they are not counted, and cancelling a task does not stop them once the task has ended. On Windows they stay in the task's job, count with the task, and end with it. Sorite does not track them by name or pid, and adds no subreaper or control groups ([ADR 0087](../adr/0087-resource-monitor.md#detached-daemons)).

Other limits:

- In-process work has counters but no CPU or memory of its own.
- AI usage is the provider's token count for the last answer; cost needs configured prices.

## Amendment 2026-12-23: launched application monitoring and profiler integration

Owner-approved P4-037A extends ADR 0087 to a run-specific **Application Monitor** for local user-launched Run/Debug/Profile and compound configurations. Reuse the existing ResourceMonitor sampler, process identity/ownership, task/debug/profile owners and shared invalidations; no second sampler or profiler subsystem. Existing Resources remains the IDE-wide view, while Run/Debug/Profiler and Resources can link to a selected run and its components. The native view is primary; shared core contracts keep other frontends compatible, without parallel UI implementation.

- Live run details: stable operation identity, configuration/project/target, resolved executable/runtime, start/end, elapsed, state, exit reason, redacted arguments/cwd, launch environment and process tree. Separate application and known descendants from build, launcher, debug adapter and collector overhead; classify unknown, detached or unattributable processes honestly. Stop/restart/open console through lifecycle owners only. Do not derive ownership from PID/name/command-line heuristics or silently include unrelated processes. PID and creation identity checked against the existing supervised owner records.
- Live CPU, memory, threads and supported I/O/handles/ports with current and observed peaks, bounded time series, gaps and sampling timestamp/cost. Preserve ADR 0087 platform units and aggregation restrictions (PSS/private Linux; private commit Windows; macOS per-process footprint; RSS/working set/footprint not exclusive totals). CPU percent of one logical core; machine-normalised fraction only labelled separately. First/unavailable sample is unknown, not zero. Report incomplete aggregate and sampler truncation.
- A multi-consumer visibility/capture lease on the existing sampler; at most one sampler for all views, no additional periodic process walk. Preserve 2 s default interval and existing process cap. Provisional bounded history: 900 samples/run, eight histories, 8 MiB aggregate; evict ended histories first, explicitly label dropped samples. Measure and revise bounds. No sampling while all views hidden unless explicit existing hidden-sampling preference or bounded capture is active; no periodic work after last lease/owned run ends. Keep final bounded summary, default session-local. No automatic persistence, telemetry or upload.
- Environment is the redacted final launch-plan record from the existing owner/credential path (name, safe value, source, masked secret reference, selected runtime, configuration and overrides). Never retain secret values in this projection; never export to clipboard/logs/AI/history or reconstruct the live environment by scraping processes. A child may change its environment; label launch-plan versus actual runtime values, unknown if not observed. Sensitive args/paths redacted; changes to run configuration affect next launch. Do not imply complete environment for wrapper/adapter launches if not available.
- Offer compatible profilers/live counters from existing profiling role, discover/provision optional dependencies through toolchains with consent. Explicit user-owned local target only; identity and permissions rechecked before attachment; no implicit attach, elevation, agent permission widening or remote transport. Stop attached collector without stopping app; target exit finalises/incompletes capture; launch-under-profiler retains normal lifecycle and requires explicit restart when needed. Present tool availability, runtime/OS compatibility, capture mode and overhead. Link to existing Profiler views rather than duplicating flame graphs or storage.

Detailed package: /next-impl/phase-4/037A-launched-application-monitor.md. P4-040–043 validate lifecycle, privacy, cross-platform evidence and independent acceptance; P4H-010/011 measure monitor and collector overhead, history/storage bounds; P4E-042 is an optional enhancement of this same foundation, not another sampler; P5-008/013 polish existing native views. Preserve physical-verification and release gates. Live run histories ([above](#programs)) and the launch record ([above](#launch-record)) exist. The profiler controls in the run context, live counters and attachment do not yet.
