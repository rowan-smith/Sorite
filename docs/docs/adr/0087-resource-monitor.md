# 0087: Resource monitor attributes process trees to their owners and samples only while shown

- Status: Accepted (2026-12-15) with amendments, at the Phase 3 030 checkpoint. Unsafe exception E-06 received final approval on 2026-12-16 and is integrated under the owner's conditions (see [Cross-platform figures](#cross-platform-figures)).
- Date: 2026-12-15
- Builds on [0054](./0054-subsystem-ownership.md) (subsystems), [0052](./0052-core-invalidation-events.md) (invalidations), [0064](./0064-unsafe-rust-exception-policy.md) (unsafe exceptions) and the process supervision of PF-011; design: [Resource monitor](../architecture/resource-monitor.md)

## Context

Phase 3 030 asks for a monitor of everything Sorite runs: the core and frontend, language servers, debuggers, builds and tests, terminals, AI, indexing and other background work, with CPU and memory per owner, shared memory not counted twice, unknowns shown as unknown, and stop, restart and unload through the lifecycle owners rather than by process id. The owner added: reuse the registries, counters and supervision that exist; no second telemetry or accounting subsystem; no sampling while the view is hidden unless the person asks; measured, bounded overhead; a native Resources tool window hidden by default.

At the checkpoint the owner approved the design and asked for Windows and macOS figures with each platform's own memory semantics, one sampler for every display, the detached-daemon limitation documented, and cross-platform validation.

## Decision

1. **A subsystem with a sampler thread.** `ResourceMonitor` holds visibility, the last sample and a sampler thread that exists only while sampling. Hidden (and `resources.sample_when_hidden` off) means no thread, no timer and no wake-ups. A sample marks `Invalidation::Resources` (vocabulary 1.12).
2. **Attribution from the owners' records.** Each turn the root collects the roots of the trees owners know: service statuses, the supervisors' live lists (owner and operation per process), terminal shells. The sampler gives each process to its nearest claimed ancestor; unclaimed children are listed as "Other processes". No counter is added; in-process work is reported from the registries' existing counters.
3. **Memory named per platform, summed only where it sums.** `MemoryMeasure` names each measure for what its platform means: Linux PSS, private (unique) and RSS; Windows private commit and working set; macOS physical footprint and RSS. None of the non-Linux measures is shown as PSS. Only PSS, private and private commit are summed, and a sum is unavailable when any process in it lacks the measure; RSS, working set and footprint appear for single processes only. Each sample lists its platform's measures and, in words, what it could not measure.
4. **Controls are owner operations.** `ResourceAction` names a language-service key, task run, debug session, terminal or package run; `Ide::resource_action` re-checks with the owner and calls its existing method. Nothing signals a pid.
5. **Bounds.** 512 processes and one sample every 2 seconds; disk use every 15 samples, at most 100,000 entries; 64 in-process rows. Each sample reports its wall time, the sampler's CPU time (where readable) and the processes read.
6. **One sampler.** Every display reads the monitor: `Ide::resource_summary` gives the latest totals only while the monitor samples, and never samples for its caller. A status-bar memory figure therefore appears only while the monitor is shown or the person has turned on `resources.sample_when_hidden`.
7. **Per platform.** Linux walks `/proc` (safe). Windows reads each supervised tree through the job object `ide-process` already holds (`win32job`, safe): its process list, the CPU time of every process ever in it, and its first process's memory. macOS, and the Windows figures jobs do not give, wait for E-06.

## Cross-platform figures

Options compared for Windows and macOS (amendment 1):

| Option | Footprint | Licence, maintenance | Correctness | Unsafe in Sorite |
|---|---|---|---|---|
| Job objects through `win32job` (already a dependency) | None added | MIT/Apache-2.0, maintained | Exact per-job CPU including ended processes; membership includes detached daemons; memory only through handles we hold | None |
| `sysinfo` 0.40 with features off | Its `system` feature pulls about 19 `windows` features, `ntapi`, and `objc2` crates on macOS | MIT, active | Memory is RSS or working set only; Windows private commit appears as "virtual memory"; no macOS footprint | None, but about 700 `unsafe` uses inside |
| `libproc` 0.15 (macOS) | Runs `bindgen` with `libclang` in every macOS build | MIT, active | Has footprint; CPU stays in Mach units, so Apple-silicon CPU needs an unsafe timebase call anyway | None |
| Narrow wrapper in `ide-sys` (E-06) | `libc` (already in the tree) and `windows-sys` 0.61 (already in the tree) | First-party | Exactly the measures named above, with identity checks | 10 registered calls |

The decision: job objects on Windows now; E-06 for macOS and for Windows' own CPU and per-process memory, **approved in principle** on 2026-12-15 and built in `ide-sys` with its platform tests. The independent review passed and the owner gave final approval on 2026-12-16; `ide-core` uses it under the integration conditions recorded in the [validation ledger](../roadmap/phase-3-validation.md#e06-integration). `sysinfo` and `libproc` were rejected for the reasons in the table.

## Detached daemons

Build tools keep servers that outlive the command that started them. Observed on Linux (2026-12-15, .NET SDK 10.0.115, Gradle 8.14.3): the Gradle daemon starts in its own session and process group and is reparented to init; the Roslyn compiler server (`VBCSCompiler`) is reparented to init but stays in the build's process group. Neither is below Sorite's process tree after the build, so the monitor does not count them, and the supervisor's group kill reaches the compiler server only while the build's root is unreaped. The MSBuild node and Kotlin daemons work the same way by design and were not observed here.

On Windows, processes started inside a job stay in it unless the job allows breakaway, which Sorite's jobs do not, so the monitor counts such servers with the task that started them, and closing the job ends them with the task.

Considered and rejected: tracking daemons by name or command line (a PID heuristic that could claim unrelated processes), becoming a Linux child subreaper (Sorite would have to reap processes it did not start, which conflicts with `std::process`), and per-task control groups (a new supervisor). Attribution stays with what the supervisors already own.

## Consequences

- The monitor costs nothing while hidden, and what it costs while shown is visible in every sample.
- Supervised processes carry the package run id as their operation, so a package command's row can be cancelled.
- Detached daemons on Linux and macOS are not counted; on Windows they count with their task and end with it.
- Windows shows CPU per supervised tree plus Sorite's own, and memory for Sorite and every current member of each tree (membership rechecked after opening); terminals are reported as not measured.
- macOS walks Sorite's descendants with identity checks and reports footprint, RSS and CPU per process (since 2026-12-16).

## Amendment 2026-12-23: launched application monitoring and profiler integration

Extend the accepted one-sampler architecture for run-specific views and bounded optional history, using existing ownership and actual launch metadata (redacted, not live environment scraping). Multiple displays share sampler leases; preserve hidden/no-work, platform memory semantics, process bounds and lifecycle controls. App versus launcher/adapter/collector attribution only when verified. P4-037A scope and proposed bounds in [Resource monitor](../architecture/resource-monitor.md#amendment-2026-12-23-launched-application-monitoring-and-profiler-integration); any new unsafe or process-ownership boundary needs existing separate review. No existing measurement semantics or privacy rule waived.
