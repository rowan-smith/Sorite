---
title: Profiling
description: How Sorite takes, reads, compares and keeps CPU profiles and benchmark results.
---

# Profiling

Sorite profiles a program with its ecosystem's own profiler, reads the capture into one shared model, and shows hotspots, a call tree and a flame graph. It also reads benchmark results and compares runs only when they ran under the same conditions ([ADR 0088](../adr/0088-profiling.md), Phase 3 031).

## Taking a profile

A run configuration of type `profile` names a project and a target. **Profile** (`profiling.profileSelected`) runs it under the profiler of the project's language.

```mermaid
sequenceDiagram
    participant P as Person
    participant C as Core
    participant L as Language provider
    participant T as Task subsystem
    participant R as Reader thread
    P->>C: Profile (run configuration)
    C->>C: make a private folder
    C->>L: profile(project, request)
    L-->>C: plan: program, args, capture file, format
    C->>T: run the plan (trust, supervision, output)
    T-->>C: the run ended
    C->>R: read the capture (bounded)
    R-->>C: profile
    C-->>P: Invalidation::Profiling, notification
```

- The plan comes from the provider (contract 3.8). JavaScript runs `node --cpu-prof`; other languages refuse with a reason until they have an adapter.
- The capture must be inside the folder the core made; a plan asking for any other place is refused before anything runs.
- The run is an ordinary supervised task, so a restricted workspace refuses it, and its output appears in Tasks.
- **Stop** keeps what the profiler wrote. Node writes nothing when stopped, and the profile then says so. **Cancel** stops the run and deletes the capture.

A capture file can also be imported: folded stacks (`perf script | stackcollapse`, py-spy `--format raw`), Chrome `.cpuprofile`, or speedscope JSON.

## What a profile shows

| Part | From |
|---|---|
| Hotspots | each function's self and total weight, recursion counted once |
| Call tree | one node per distinct call path |
| Flame graph | the call tree laid out by weight; slivers under a fraction are left out and the layout says so |
| Comparison | each function's share of the total in two profiles that count the same unit |
| Source | a known frame whose file is inside an open folder, at its line |

Frames the profiler could not name are shown as `[unknown]` and never opened. A capture cut by a bound is marked incomplete, with the count of what was left out.

## Benchmarks

`import_benchmark` reads Google Benchmark JSON, pytest-benchmark JSON, or a Criterion `estimates.json`; a `benchmark` run configuration can be run with its results file read when it ends (a file the run did not write is never read). Each run keeps its workload, environment (machine, CPU, interpreter) and configuration (build type, commit).

Two runs are compared only when framework, workload, environment and configuration match. Otherwise the comparison is refused with every difference listed. A change smaller than the runs' spread is marked as within noise.

## Privacy and retention

:::warning Captures are private data
A capture holds function names, file paths and sometimes arguments of the person's code.
:::

- Captures are written to an owner-only temporary folder made for each profile.
- Sorite keeps 16 profiles and 32 benchmark runs for the session; the oldest finished one goes first.
- Deleting a profile, or closing Sorite, deletes its capture. An imported file is the person's and is left alone.
- Nothing is uploaded. **Export Profile** copies a capture to a file the person picks, and never replaces an existing file.

## Bounds

| Bound | Value |
|---|---|
| Capture size | 128 MiB |
| Frames / nodes / depth | 500,000 / 2,000,000 / 1,024 |
| Flame-graph rectangles | 100,000 |
| Benchmark results file | 16 MiB |
| Profiles / benchmark runs kept | 16 / 32 |

## Where it lives

| Piece | Place |
|---|---|
| Readers, model, comparison | `crates/ide-profiling` |
| Provider contract | `ide-language-api` `profiling` module, `ProviderRole::Profiling` |
| Node adapter | `extensions/languages/javascript/src/profiling.rs` |
| Subsystem | `ide-core/src/profiling.rs` (`ProfilingState`) |
| View | `profiler`, bottom dock; flame graphs and comparisons as editor tabs (native workbench) |

## Not built yet

Attaching to a running process; memory, allocation, GC and thread-contention profiles (P2); profilers for the other languages; keeping profiles across sessions.
