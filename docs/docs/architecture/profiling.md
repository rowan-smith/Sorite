---
title: Profiling
description: How Sorite takes, reads, compares and keeps CPU profiles and benchmark results.
---

# Profiling

Sorite profiles a program with its ecosystem's own profiler, reads the capture into one shared model, and shows hotspots, a call tree and a flame graph. It also reads benchmark results and compares runs only when they ran under the same conditions ([ADR 0088](../adr/0088-profiling.md), Phase 3 031 to 033).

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
    C->>R: convert (if the plan says), read, locate frames
    R->>L: locate_profile_frames (frames without a file)
    R-->>C: profile
    C-->>P: Invalidation::Profiling, notification
```

- The plan comes from the provider (contract 3.8). Languages with a profiler today:

  | Language | Profiler | What it profiles | Source of a frame |
  |---|---|---|---|
  | JavaScript, TypeScript | `node --cpu-prof` (built into Node); TypeScript through Node's type stripping (22.6+), nothing compiled | a `.js`, `.mjs`, `.cjs`, `.ts`, `.mts` or `.cts` script | the capture's file and line |
  | Python | `py-spy` (MIT; installed by the person with `pip install py-spy`), with the project's interpreter | a `.py` script | the capture's file and line |
  | Rust, C, C++ | Linux `perf` (DWARF unwinding at 499 Hz, `--max-size 256M`), printed by `perf script` with source lines | a built binary: its path, a Cargo binary in `target/debug` or `target/release`, or an executable under `build`, `builddir`, `out` or `cmake-build-debug` | the binary's debug line tables, read by `perf script` |
  | Java | Java Flight Recorder (built into the JDK 11+), printed by the JDK's `jfr print` with the whole stacks | a `.java` file, a `.jar`, or a built main class (`target/classes`, `build/classes/java/main`) | class to `package/Outer.java` in the project's source roots, at the sample's line |
  | C# (.NET) | `dotnet-trace` (Microsoft, MIT; installed by the person with `dotnet tool install --global dotnet-trace`) | the built `.dll`, or the project's newest build output | the assembly's portable PDB (embedded or beside it): the method's first line |

  Other languages refuse with a reason. Nothing is built for the person: a target that has not been built is refused with what to do.
- **Privilege is never raised.** py-spy samples its own child (no extra privilege on Linux; macOS needs root, so it fails there with py-spy's message). Native profiling is refused off Linux, and refused with the reason when `kernel.perf_event_paranoid` is above 2; Sorite never changes that setting, never runs `sudo` and never attaches to processes it did not start. Some kernels refuse every perf event even at that level (the hosted CI runners' kernel does); the capture then fails with perf's own reason. The real `perf` tests first probe whether a minimal `cpu-clock` event can be recorded: if not, they report the environment as unavailable with that reason (on stderr and in the file named by `SORITE_UNAVAILABLE_REPORT`) instead of passing or failing; with `PERF_CAPABLE_REQUIRED` set, as on a runner known to be capable, they fail. Plans, parsing, permissions, cancellation and the refusal paths are tested everywhere, without perf.
- When a profiler writes a format only its own tools read, the plan names a **conversion** (contract 3.9). The core runs it after the capture appears, supervised, in the capture's folder, with its output bounded like a capture. A missing or failing converter fails the profile with the reason.
- When frames carry no file, the core asks the provider to **locate** them (contract 3.9), on the reader thread. Only absolute paths inside the project are kept; overloads that cannot be told apart, runtime frames and anything outside are left without a file, so they never open.
- The capture must be inside the folder the core made; a plan asking for any other place is refused before anything runs.
- The run is an ordinary supervised task, so a restricted workspace refuses it, and its output appears in Tasks.
- **Stop** keeps what the profiler wrote. Every profiler here writes when the program ends by itself, so a stopped run usually has no capture, and the profile then says so. **Cancel** stops the run (and any conversion) and deletes the capture.

A capture file can also be imported: folded stacks (`perf script | stackcollapse`, py-spy `--format raw`), Chrome `.cpuprofile`, speedscope JSON (every thread, each under a frame named after it), `jfr print` output (text or `--json`), or `perf script` output with the fields `comm,tid,ip,sym,srcline` (Rust names are demangled).

V8 sampling heap profiles (`.heapprofile` from Node `--heap-prof` or DevTools allocation sampling) import the same way (Phase 3 037): the weights are bytes of sampled allocations still live when the profile was taken, the flame graph and hotspots show bytes, and a heap profile is never compared with a CPU profile. Since P4-025 a profile configuration can ask for allocations (`profile_kind = "allocations"`, contract 3.23 `ProfileRequest::kind`): Node `--heap-prof`, Flight Recorder `jdk.ObjectAllocationSample`, Valgrind Massif (the shared `massif_plan`, Linux) and memray (its speedscope conversion, written to a file named by `ProfileConversion::output`). Each format's bytes mean something different (live at exit, sampled allocations, the largest heap snapshot, peak heap), so allocation profiles of different formats are not compared. Flight Recorder GC pauses and lock waits are read into the profile's timeline, and captures that name threads give per-thread weights ([ledger](../roadmap/phase-4-validation.md#p4-025)).

Profiles kept by name (P4-025) are copied, with the frame locations their provider found, into owner-only folders under the cache (`profiles/<id>/`), listed when the Profiler is first shown and read only when opened; `profiling.kept_days` and a bound of 32 limit them.

:::note dotnet-trace's own frames
dotnet-trace puts the time itself under pseudo-frames: `CPU_TIME`, `UNMANAGED_CODE_TIME` and `BLOCKED_TIME` below each method, and the process and thread above. Sorite shows them as written, so in a .NET profile a hot method's time is its **total**, and `CPU_TIME` heads the self-time list.
:::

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

- Captures are written to an owner-only folder made for each profile in Sorite's cache folder ([why there](./security.md#shared-temporary-folder)).
- Sorite keeps 16 profiles and 32 benchmark runs for the session; the oldest finished one goes first.
- Deleting a profile, or closing Sorite, deletes its capture. An imported file is the person's and is left alone.
- Nothing is uploaded. **Export Profile** copies a capture to a file the person picks, and never replaces an existing file.

## Bounds

| Bound | Value |
|---|---|
| Capture size (read, or a conversion's output) | 128 MiB |
| `perf.data` written | 256 MiB (perf stops recording) |
| Frames / nodes / depth | 500,000 / 2,000,000 / 1,024 |
| Flame-graph rectangles | 100,000 |
| Benchmark results file | 16 MiB |
| Profiles / benchmark runs kept | 16 / 32 |

## Where it lives

| Piece | Place |
|---|---|
| Readers, model, comparison | `crates/ide-profiling` |
| Provider contract | `ide-language-api` `profiling` module, `ProviderRole::Profiling` |
| Adapters | `extensions/languages/{javascript,java,dotnet,python,rust,cpp}/src/profiling.rs`; the shared native plan `ide_language_api::profiling::perf_plan` |
| Subsystem | `ide-core/src/profiling.rs` (`ProfilingState`) |
| View | `profiler`, bottom dock; flame graphs and comparisons as editor tabs (native workbench) |

## Recording a program that runs already {#running-program}

`Ide::record_process` records one process of a program the person runs or debugs, without restarting it (P4-037A, provider contract 3.44, `ide-core/src/profiling/live.rs`). The provider names a short command that starts the recording, one that ends it, and the text that says it started: some tools report a refusal with a successful exit. Everything after that is an ordinary profile.

- **Which process.** It must be in the resource monitor's latest sample (at most 10 s old) below a task or debug session that still runs and that the person answers for. An agent's programs are not offered, and agents have no tool for this. Before the start the process is read again: it must be the person's own, not elevated, and of the kind the provider named. Before the end it must still be the same process, by its start time.
- **The program goes on.** Ending, cancelling or losing a recording never signals it. A cancelled recording is ended in the program first, then its folder is deleted. When the program ends first, the file it left is read; without one the profile fails and says so.
- **Limits.** One recording per program, 30 s per command, the capture only inside the private folder.

Java is the only language with this today, through the JDK's `jcmd`: the virtual machine records itself with Flight Recorder's `profile` settings and keeps the latest 10 minutes, at most 100 MB. The recording has a name of its own, so ending it ends no other.

| Tool | Why it is not offered for a running program |
|---|---|
| `dotnet-trace`, `perf` | They run for as long as they record; the plan knows only commands that end by themselves |
| `py-spy` | The same, and Linux by default lets a program inspect only its own children |
| Node.js | Its profiler is reached through the inspector, which must be on from the start |
| Valgrind, memray | They must start the program |

The window then says that a profile configuration records the program from its start. Live runtime counters (`dotnet-counters`) are not read.

## Not built yet

- Recording a running program of a language other than Java ([why](#running-program)), and any program Sorite did not start.
- Heap snapshots with retained sizes (V8 `.heapsnapshot`, `hprof`, `.gcdump`), .NET allocation and GC events, `dotnet-counters` and live runtime counters are not read (P4-025 limits); no view claims them.
- Native profiling on macOS and Windows (perf is Linux-only; samply, Instruments and ETW were not adopted yet).

## Amendment 2026-12-23: launched application monitoring and profiler integration

P4-037A adds a capability-driven connection from the launched [application monitor](./resource-monitor.md#amendment-2026-12-23-launched-application-monitoring-and-profiler-integration) to existing profiling state and readers. Extend the provider contract only as needed for typed owned local process identity, attach/counter plans, required runtime/collector, output format, capture lifetime, permission and cancellation; retain existing launch-under-profiler plan. Revalidate run identity and ownership before starting, explicit user action only; no arbitrary host attachment, elevation or agent/remote scope expansion. Stop/detach an attached collector without killing the target; exit/cancel/revocation cleans owned collectors, marks incomplete capture and does not leave a poller. Launch-only backend explicitly offers profile/restart, not live attach. Discover compatible runtime built-ins and existing tools first; use ADR 0061 on-demand consent for missing dependencies; no default external bundle. Provide one real supported attachment/counter slice where tooling permits, record unavailable platform/backend evidence, carry remaining .NET allocations/GC, runtime counters and heap retention honestly. Existing CPU/allocations, captures, reader limits, session/kept privacy, comparison rules and source navigation remain. Runtime counters name their own units (GC/heap not process RSS) and are optional explicit bounded capture, not always-on telemetry. No new profiler implementation or unsafe boundary authorised.
