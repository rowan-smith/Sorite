---
title: Profiling and resources
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Profiling and resources

Find where your program spends CPU time or allocates memory with each language's own profiler, compare benchmark runs, and see what Sorite and the tools it started are using.

## Profile a program

1. Create a run configuration of type **Profile** for the target (**Edit Run Configurations…**), or pick an existing one on the [toolbar](./toolbar.md).
2. Choose **Profile**. The program runs under the profiler of its language as an ordinary task, in a [trusted folder](../architecture/security.md).
3. When it ends, the profile opens with **hotspots** (self and total time per function), a **call tree** and a **flame graph**. Select a function to open its source line. A function that ran at several lines is listed once and opens at its heaviest line; the call tree and the flame graph keep the lines apart.

| Language | Profiler (you install it unless noted) |
|---|---|
| JavaScript and TypeScript | Node's own CPU profiler (TypeScript runs through Node's type stripping, nothing compiled) |
| Python | py-spy |
| Java | Java Flight Recorder (part of the JDK) |
| C# and .NET | dotnet-trace |
| Rust, C and C++ | Linux `perf` (Linux only) |

<ThemedImage
  alt="A CPU profile of a Node.js program as a flame graph in the Profiler."
  sources={{
    light: useBaseUrl('/img/docs/guides/profiling-and-resources/flame-graph-light.png'),
    dark: useBaseUrl('/img/docs/guides/profiling-and-resources/flame-graph-dark.png'),
  }}
/>

### Allocation profiles

Set **Measure** to **Allocations** in the configuration (`profile_kind = "allocations"` in the file). The profile then counts **bytes** by allocation stack, and the same hotspots, call tree and flame graph show where memory was allocated.

| Language | Allocation profiler | What the bytes are |
|---|---|---|
| JavaScript and TypeScript | Node `--heap-prof` (built in) | Sampled allocations still live when the program exits |
| Python | memray, installed in the project's interpreter (Linux and macOS) | Allocations live at the peak of heap use |
| Java | Java Flight Recorder allocation samples (part of the JDK) | Sampled allocations, each weighted with the bytes it stands for; the allocated class is the innermost frame |
| Rust, C and C++ | Valgrind Massif (Linux only) | Heap live at the largest snapshot Massif took; programs run many times slower |
| C# and .NET | Not available yet | Refused with the reason |

<ThemedImage
  alt="An allocation profile of a Node.js program: loadOrders and groupByItem hold almost all of the memory."
  sources={{
    light: useBaseUrl('/img/docs/guides/profiling-and-resources/allocations-light.png'),
    dark: useBaseUrl('/img/docs/guides/profiling-and-resources/allocations-dark.png'),
  }}
/>

### Threads, timeline and links

- **Threads and Timeline** shows each thread's share when the capture says which thread ran each stack (Java, `perf`, dotnet-trace). Java recordings of either kind also list **GC pauses** and **lock waits** with their duration and thread; select a lock wait to open where the thread waited.
- Right-click a hotspot for **Open Source**, **Find Tests for This File** (the [affected tests](./testing.md#affected-tests) of the function's file, each with why it was found) and **Show File History**.

:::warning[Bytes are not time]

Allocation profiles are compared only with other allocation profiles. Node and Java sample, so small allocations can be missing, and a Java program that ends within a second or so shows only part of what it allocated; Massif shows only what is still allocated at its snapshot.

:::

**Stop Profiling** keeps what the profiler wrote; most profilers write only when the program ends, so a stopped run usually has no profile and says so.

**Import Profile…** opens a capture made elsewhere: folded stacks, Chrome `.cpuprofile`, speedscope JSON (including memray's), `jfr print` (text or JSON), `perf script` output, V8 heap profiles and Massif files. **Export Profile…** saves one.

### Compare and keep profiles

- **Compare** shows each function's share in two profiles that count the same thing. CPU and allocation profiles are never compared, nor allocation profiles of different profilers. Differences that remain are listed above the result: other profilers, other run configurations, or an incomplete profile.
- Profiles last for the session unless you keep them. **Keep…** saves one under a name; **Rename…** changes it; **Delete** removes the kept copy too. Kept profiles are listed the next time the Profiler opens and are read when you select one, with their source places.
- Kept profiles are deleted after **`profiling.kept_days`** days (30 by default). They stay on this machine, in an owner-only folder in Sorite's cache.

:::note[Nothing is raised]

Sorite never runs `sudo`, never changes `kernel.perf_event_paranoid` and never records a program it did not start. Native profiling with `perf` is refused off Linux, and with the reason when the system does not allow it. py-spy needs root on macOS, so it fails there with py-spy's own message.

:::

## Benchmarks

**Import Benchmark Results…** reads Google Benchmark JSON, pytest-benchmark JSON and Criterion `estimates.json`. **Compare Benchmark Runs…** compares two runs only when the workload, machine and configuration match, lists every difference otherwise, and marks a change smaller than the runs' spread as within noise.

## Resources

### Your programs {#your-programs}

While you run or debug something, **Your programs** at the top of the **Resources** window shows how it uses CPU and memory over time.

![The Resources window beside a Python script that builds a list in steps: its CPU use goes up and down while its memory rises to 208 MiB, with its one process listed under the charts and an Output button.](/img/docs/guides/profiling-and-resources/program-dark.png)

- Each chart says the value now and the highest one seen. 100% CPU is one core fully used. The window looks every 2 seconds while it is shown, so a short peak can be missed.
- A break in a line means nothing was measured then, for example while the window was hidden.
- **Output** opens the run's output and **Debugger** the debug session. Under the charts are the number of processes and threads (Windows gives no thread count) and a line for each process.
- Under a debugger only your program is counted, not the debugger. A program that was already running when you attached is not measured, because Sorite did not start it.
- A program that ended stays listed with its charts until you choose **Clear Ended**. Sorite keeps the last eight and forgets them when it closes; nothing is written to disk.

- **Stop** ends the program and **Run Again** starts it once more. **Show CPU and Memory** in the Run and Debugger windows brings you here.

**How it was started** unfolds the program, its arguments, its folder and its variables, grouped by where each came from: this run, the project, the chosen tools, the build tool, or Sorite's own environment.

![The same window with How it was started unfolded: the Python program, its argument, the folder, the variable ORDERS_FILE with its value and SHOP_TOKEN with its value hidden, then PATH and a folded list of inherited variables.](/img/docs/guides/profiling-and-resources/program-start-dark.png)

- Secrets are never shown, and neither are values whose name or form looks like one (`API_TOKEN`, a password in a web address). Such a value can still be missed if nothing marks it: keep secrets in the [credential store](../architecture/run-configurations.md#files-and-precedence).
- These are the values at the start. Sorite does not look into the running program, which may have changed them.
- For a debugged program the list has only what you and the project set, because the debugger passes on its own variables too.

#### Record a running Java program {#record-running}

When something is slow right now, you don't have to start again under a profiler. Under the charts of a running Java program, choose **Record CPU** or **Record Allocations**.

![The Resources window beside a running Java program: its CPU and memory over time, its one process, and the buttons Record CPU and Record Allocations.](/img/docs/guides/profiling-and-resources/record-dark.png)

Let it work for a while, then choose **Stop Recording**. The program goes on, and the Profiler opens with what took the time.

![The Profiler with the recording: half of the time in the random number generator and half in ImportOrders.price, while the program is still running.](/img/docs/guides/profiling-and-resources/recorded-dark.png)

- It needs a JDK 11 or later (`jcmd` and `jfr`), and the program must run as you.
- On Windows only the program Sorite started itself is recognised as Java. One that a build tool started, such as `mvn exec:java`, is not offered; run its main class instead.
- The recording keeps the last 10 minutes, at most 100 MB. A program that ends first writes its recording as it closes, and Sorite shows that.
- **Cancel** in the Profiler ends the recording and deletes it.
- With several Java processes, for example Maven and the program it starts, each has its own buttons.
- For other languages, start the program with a [profile configuration](#profile-a-program) instead.

### Everything Sorite started

The **Resources** window (**View → Resources**, right dock) lists Sorite and everything it started, grouped by owner: language servers, builds and tests, debug sessions, terminals and package operations.

- Each row shows CPU, memory and threads, using the platform's own measures: PSS and private memory on Linux, private commit and working set on Windows, footprint and RSS on macOS. A figure the system does not give reads *unavailable*, never zero.
- Actions go through the owner: restart or unload a language server, cancel a task or package operation, stop a debug session, close a terminal.
- The window samples only while it is shown; **Sample while hidden** (`resources.sample_when_hidden`) keeps it going. The last line shows what sampling itself cost.

![The Resources panel: memory of Sorite, rust-analyzer and the toolchain processes, with Restart and Unload for the language server, and disk used by toolchains.](/img/docs/guides/profiling-and-resources/resources-dark.png)

## Limits

- Allocation profiles for .NET, heap snapshots (retained sizes) and live runtime counters are not available yet.
- Only Java programs can be recorded while they run, and only those Sorite started. Only profiles you keep last beyond the session.

Detail: [Profiling](../architecture/profiling.md), [Resource monitor](../architecture/resource-monitor.md).
