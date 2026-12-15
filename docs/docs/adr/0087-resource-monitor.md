# 0087: Resource monitor attributes process trees to their owners and samples only while shown

- Status: Proposed (2026-12-15), for the Phase 3 030 checkpoint.
- Date: 2026-12-15
- Builds on [0054](./0054-subsystem-ownership.md) (subsystems), [0052](./0052-core-invalidation-events.md) (invalidations) and the process supervision of PF-011; design: [Resource monitor](../architecture/resource-monitor.md)

## Context

Phase 3 030 asks for a monitor of everything Sorite runs: the core and frontend, language servers, debuggers, builds and tests, terminals, AI, indexing and other background work, with CPU and memory per owner, shared memory not counted twice, unknowns shown as unknown, and stop, restart and unload through the lifecycle owners rather than by process id. The owner added: reuse the registries, counters and supervision that exist; no second telemetry or accounting subsystem; no sampling while the view is hidden unless the person asks; measured, bounded overhead; a native Resources tool window hidden by default.

## Decision

1. **A subsystem with a sampler thread.** `ResourceMonitor` holds visibility, the last sample and a sampler thread that exists only while sampling. Hidden (and `resources.sample_when_hidden` off) means no thread, no timer and no wake-ups. A sample marks `Invalidation::Resources` (vocabulary 1.12).
2. **Attribution from the owners' records.** Each turn the root collects the roots of the trees owners know: service statuses, the supervisors' live lists (owner and operation per process), terminal shells. The sampler reads the operating system's process tree below Sorite and gives each process to its nearest claimed ancestor; unclaimed children are listed as "Other processes". No counter is added; in-process work is reported from the registries' existing counters.
3. **Memory as PSS and private.** Rows and totals sum PSS and private memory; RSS appears only for a single process. A measure a process lacks makes its row's sum unavailable.
4. **Controls are owner operations.** `ResourceAction` names a language-service key, task run, debug session, terminal or package run; `Ide::resource_action` re-checks with the owner and calls its existing method. Nothing signals a pid.
5. **Bounds.** 512 processes and one sample every 2 seconds; disk use every 15 samples, at most 100,000 entries; 64 in-process rows. Each sample reports its wall time, the sampler's CPU time and the processes read.
6. **Linux first.** Per-process figures come from `/proc`. Other platforms report them unavailable until an OS-API implementation is approved.

## Consequences

- The monitor costs nothing while hidden, and what it costs while shown is visible in every sample.
- Supervised processes now carry the package run id as their operation, so a package command's row can be cancelled.
- A detached daemon leaves the tree and is not counted.
- Windows and macOS figures need either `unsafe` OS calls under ADR 0064 or a dependency: open.
