# 0088: Profiles through each ecosystem's profiler, read and kept privately by the core

- Status: Accepted (2026-12-15, by the owner), Phase 3 031
- Date: 2026-12-15
- Builds on [0051](./0051-contribution-registries.md) (registries), [0052](./0052-core-invalidation-events.md) (invalidations), [0054](./0054-subsystem-ownership.md) (subsystems), [0063](./0063-run-configurations.md) (run configurations); design: [Profiling](../architecture/profiling.md)

## Context

Phase 3 031 asks for CPU profiles of a person's program (start, stop, cancel; hotspots, call tree, flame graph, source navigation, history, comparison, imports), benchmark runs compared only under equal conditions, unknown symbols shown as unknown, and captures treated as the private data they are. Memory, allocation, GC and contention profiles are P2. The core must stay free of language semantics, and new views are native only.

## Decision

1. **Profilers belong to languages.** Provider contract 3.8 adds `ProviderRole::Profiling` and `profile(project, request) -> ProfilePlan`: the program and arguments that run the target under the ecosystem's own profiler, the capture file it writes inside a folder the host made, its format, whether a stopped run still writes one, and what it needs. The first adapter is JavaScript's: Node's built-in `--cpu-prof`. A plan that would write outside the folder is refused before anything runs.
2. **The host runs it as a task.** A run configuration of kind `profile` is started through the task subsystem (supervision, trust, output, cancellation) with the configuration's variables. Profiling is a run-configuration type, not a fixed toolbar button.
3. **One shared model and bounded readers.** The `ide-profiling` crate reads folded stacks, Chrome `.cpuprofile` and speedscope files into one call tree with hotspots, flame-graph layout and comparison, and Google Benchmark, pytest-benchmark and Criterion results with their metadata. Every reader is bounded (128 MiB capture, 500,000 frames, 2,000,000 nodes, depth 1,024) and marks what a bound cut. Reading runs on a worker thread.
4. **Unknown stays unknown.** Frames a profiler could not name are `[unknown]`; source navigation opens only a known frame whose file is a local file inside an open folder, and says why otherwise.
5. **No misleading comparison.** Profiles compare by each function's share of its total, and only when both count the same unit. Benchmark runs compare only when framework, workload, environment and configuration match; otherwise every difference is listed.
6. **Captures are private.** They are written to an owner-only temporary folder, kept for the session (16 profiles, 32 benchmark runs), deleted with their profile or when Sorite closes, never uploaded, and leave the machine only through an explicit export that never replaces a file.
7. **Subsystem and signals.** `ProfilingState` owns profiles and runs; changes mark `Invalidation::Profiling` (vocabulary 1.13); progress and outcomes go through the notification service, whose cancel cancels the profile. The view `profiler` sits in the bottom dock; flame graphs and comparisons open as editor tabs in the native workbench.

## Consequences

- Each further profiler (py-spy, `perf`, async-profiler) is a provider plan plus, at most, a reader for its format, a conversion step and frame locations (see the addendum); the core does not change.
- Node writes its capture only when the program exits by itself; a stopped Node profile says so instead of showing nothing.
- Attaching to a running process (since 2026-12-25 for [Java programs Sorite started](../architecture/profiling.md#running-program)), and memory, allocation, GC and contention profiles, are not built (P2).
- Captures are not kept across sessions; history is the session's list.

## Addendum: conversion and frame locations (Phase 3 032 and 033, accepted 2026-12-15)

The first managed profilers showed that "a provider plan plus a reader" is not always enough, so contract 3.9 adds two optional parts. Both are additive; existing providers are unchanged.

- **Conversion** (`ProfilePlan::convert`). Java Flight Recorder writes a binary recording that only the JDK's `jfr` tool reads. The plan names that tool; the core runs it supervised, in the capture's private folder, with output bounded like a capture, and reads its standard output. No binary JFR parser is added to Sorite.
- **Frame locations** (`LanguageProvider::locate_profile_frames`). dotnet-trace frames name a method but no file. The provider maps them to source through the assembly's portable PDB, which the .NET extension already reads; the core keeps only absolute paths inside the project. Java frames are located the same way from class and package. Called on the reader thread, at most 4,096 frames.

Contract 3.10 (Phase 3 033) adds `CaptureFormat::PerfScript` and a shared, data-only `perf_plan` for native programs: `perf record` with DWARF unwinding, converted by `perf script` with source lines. The plan is refused off Linux and when the kernel forbids unprivileged sampling; Sorite never raises privilege.

The owner accepted the addenda for contracts 3.9 and 3.10 at the Phase 3 035 checkpoint. Real `perf` slices are validated by capability: where the kernel refuses even a minimal software event, they report the environment as unavailable with the exact reason, and a capable Linux runner must pass them before final acceptance (see [Profiling](../architecture/profiling.md)).

Rejected: reading `.nettrace` or `.jfr` in Sorite (two large binary formats for what the ecosystems' own tools already export), and locating frames in the core (language knowledge in the core).

## Alternatives considered

- **A profiler bundled in Sorite** (sampling through ptrace or OS APIs): new unsafe code and per-platform work, while each ecosystem already has a maintained profiler.
- **Keeping captures in the workspace**: they hold private names, paths and arguments and would be committed or shared by accident.
- **Comparing absolute times across runs**: misleading when the runs' lengths or machines differ; shares and metadata checks are honest.

## Amendment 2026-12-23: launched application monitoring and profiler integration

Owner requests P4-037A live attachment and optional counters through the existing profiling role and launched Application Monitor. Preserve launch-only plans and one shared bounded reader/state, explicit user consent, verified local owned identity, trust, tool/version compatibility and cleanup. Attached collector stop does not stop target. Only reviewed provider plans; no arbitrary process attachment, privilege escalation, raw live environment reads or new agent/remote authority. Core contracts extended minimally and reviewed before rollout; first real supported slice, other unavailable collectors labelled. Existing capture privacy/retention stays. Built for Java on 2026-12-25 ([how it works](../architecture/profiling.md#running-program)); no other tool here can yet. See [profiling](../architecture/profiling.md#amendment-2026-12-23-launched-application-monitoring-and-profiler-integration).
