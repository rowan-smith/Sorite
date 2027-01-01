---
title: Benchmarking
---

# Benchmarking

These tools produce the numbers on the [performance page](../performance.md). Always use release builds and record the environment.

## Workloads in turns: `bench.py` {#bench}

`tools/perf/bench.py` runs the workloads of Phase 4H on one or more builds and keeps every raw figure in one file. The workloads are in `tools/perf/workloads.toml`: what each covers, what it runs, the repository it is pinned to and, for the areas nothing measures yet, why.

```sh
python3 tools/perf/bench.py list
xvfb-run -a -s "-screen 0 1280x800x24" python3 tools/perf/bench.py run \
    --build before=old/sorite,old/sorite-perf --build after=target/release/sorite,target/release/sorite-perf \
    --workloads compare --runs 10 --machine virtual --fake-lsp target/debug/ide-fake-lsp --out result.json
python3 tools/perf/bench.py summary result.json --against before
```

```mermaid
flowchart LR
  W[workloads.toml] --> B[bench.py: builds in turns]
  B --> A["the app's own --perf options"]
  B --> D[a scripted window]
  B --> P[sorite-perf on pinned repositories]
  A & D & P --> R[(one file: conditions and every raw figure)]
  R --> S[summary: medians, spread, differences that repeat]
```

- **In turns.** Round 1 runs A then B, round 2 runs B then A. A machine that gets slower meets both alike.
- **At least ten rounds** for a comparison. The summary compares the runs of one round with each other and calls a difference *clear* when at least nine in ten go the same way. By chance that happens about once in 50 figures, so in a table of 200 figures some clear ones mean nothing.
- **Spread** (`±`) is half the distance between the quartiles as a share of the median. A difference smaller than the spread needs more rounds, not a better story.
- **Own and external.** Sorite and its helpers are counted apart from the programs it starts: language servers, shells, build tools. Processor time of a workload is also given for each kind of thread, which tells work of the workload from work that happens to run at the same time.
- **The program is read whole before every run** that is not a cold one. How much of its file counts as memory depends on how the system had read it before: 54 or 70 MiB for the same build. Compare figures of memory only when both sides were taken this way.
- **What a page of memory is**: program, libraries, heap, other files. The size of the file on disk says nothing about it, and the other way round.
- **Cold** means that the page cache was dropped before the run (Linux, root).
- **Skipped is written down.** A workload that needs a program or a repository that is not there is in the file with the reason. A failed run is in it too.

Linux with X11 only. On Windows, macOS and physical machines use [the kit](./native-benchmarks.md).

### Hours of use: `soak.py` {#soak}

`tools/perf/soak.py` drives a real window for as long as you say, in rounds of about 14 seconds: large files switched and edited, many files opened and closed, a search, 100,000 lines in a terminal, another folder and back, a pause. Each round ends as it began, so memory that grows from one to the next is kept by Sorite.

```sh
xvfb-run -a -s "-screen 0 1280x800x24" python3 tools/perf/soak.py --app target/release/sorite --minutes 180 --out soak.jsonl
python3 tools/perf/soak.py --summary soak.jsonl
```

The file has a line for each round: memory, its highest value, threads, processor time in all and of the allocator, how often threads waited, and how long each kind of step took.

The same script reads Windows and macOS through what those systems offer without a special right, so the columns are not the same everywhere: compare a system with itself. A session on a runner without a screen of its own says nothing about graphics drivers, sleep or a second screen.

**When.** They take hours and are started by hand, for the assessment at the end of a phase and before a release:

| What | How |
|---|---|
| Core, hours, Linux and Windows | `ci.yml` by hand with `reliability` and `soak_minutes` |
| What memory of the core is made of, Windows | `ci.yml` by hand with `long_sessions` = `windows-memory`. The debugger's figures come with the round figures: what the heaps have taken and what of it is free. Which blocks are in use it does not tell there |
| Window, hours, Windows and macOS | `ci.yml` by hand with `long_sessions` = `window`. A job ends after six hours at most, so the session is shorter; write down how long it was |
| Window, eight hours, Linux | `soak.py --app … --minutes 490` on a machine |

A session that was cut off is reported with the length it had. A rise is described, never rounded away, and "no growth" is not claimed: these figures show what was held in one workload for one length of time.

## Against the last milestone {#milestones}

```sh
python3 tools/perf/bench.py report result.json --against milestone --build now --out report.md
```

A weekly run, and a manual run of `ci.yml` with `performance` ticked, builds this commit and the milestone of `tools/perf/milestone.toml`, measures both in turns on one machine and keeps the raw figures and the report for 90 days. Figures of two runs come from two machines and are not compared; the difference to the milestone is. The raw figures of a milestone go to `docs/docs/roadmap/data`.

The report names a figure when all three are true: the difference has the same direction in nine of ten rounds, it is larger than what either build varies by itself, and it is over the allowance in `tools/perf/budgets.toml`. Budgets are advisory. A figure never fails a build, and the command ends well however bad the figures are.

### A figure was named: what to do {#flagged}

1. **Look at the raw figures** and the ranges in the report. A second group of slow rounds on one side points to the machine.
2. **Measure again** on a quiet machine: only that workload, both builds, ten rounds.
3. **Find the change.** Build commits between the two and halve the distance. `perf record` on both builds says where the time went; the processor time for each kind of thread says whether it is the workload's own work.
4. **Decide, and write it down** in the ledger of the current phase: a defect to correct, the cost of something wanted, or the measurement itself. A cost names the change that brought it and who accepted it.
5. **Never** raise a budget, change a workload or move the milestone to make the name go away. The milestone moves only at an owner checkpoint.

### What may fail a build {#gates}

Only checks that count and do not measure time:

| Check | What it counts |
|---|---|
| `crates/ide-core/tests/returns_to_rest.rs` (Linux) | Open files, threads and programs after a project was left, against the first rounds. A leak of each kind is made on purpose to show that it is seen |
| `crates/ide-core/tests/soak.rs` (in the weekly job, Linux) | The same over minutes or hours of work |
| `apps/desktop-web/scripts/memory_cycles.py` | Growth of the WebView's page after 20 openings of a large file |
| Limits of caches and queues | Tests beside each cache and queue |

## Core benchmarks: `sorite-perf`

```sh
cargo build --release --workspace --bins
target/release/sorite-perf --iterations 30            # table
target/release/sorite-perf --iterations 30 --json     # machine-readable
target/release/sorite-perf --rust-analyzer            # also start the real rust-analyzer
target/release/sorite-perf --operations DIR           # indexing, search, version control and packages in a copy of a repository (it writes into it)
target/release/sorite-perf --appearance                # icon packs: choosing, resolving, drawing, switching
target/release/sorite-perf --extension-baseline       # extension management baseline (EM-001): start, first use, disable, cycles
```

It generates a deterministic sample workspace (500 small Rust/TypeScript files in 20 directories, 100 KB, 900 KB and 2 MB files, a 1 MB text file, excluded build directories) in a temporary directory and measures: session + workspace open, file open by size and language, typing/backspace/undo per keystroke (including the share spent re-parsing), typing that produces invalid code, the per-frame work of drawing 60 lines of another document, caret movement, language-service activation, and process-tree memory at several points.

Real repositories: `target/release/sorite-perf --corpus DIR …` runs the dogfooding workflows on one checked-out repository; `tools/perf/corpus.py` fetches the pinned corpus and runs every entry ([dogfooding corpus](./dogfooding.md)).

## Language servers and inactive extensions

- `tools/perf/language_servers.py CASE --out FILE` measures a real language server as Sorite starts it, and with one setting changed at a time: time to the first whole answer, number of uses found, memory of the process tree. A setting that changes the number of uses is not a saving. The servers must be installed and they run the project's code ([results](../roadmap/phase-4e-validation.md#p4e-072-servers)).
- `tools/perf/inactive_extensions.py` measures what installed but inactive extensions cost ([results](../roadmap/phase-4e-validation.md#p4e-001-baseline)).

## Desktop measurements

```sh
sorite --perf-startup FILE           # time to first built UI and first presented frame, then exit
sorite --perf-idle-memory 30 FILE    # process-tree memory after 30 s, then exit
sorite --perf-typing 300 FILE        # type 300 chars (one per frame), report UI pass and frame CPU
```

Output is one JSON line per metric. Headless machines can use `xvfb-run -a -s "-screen 0 1440x900x24"`.

## Comparing the egui and WebView apps

Both apps run the same named workloads with `--perf-workload NAME`: 50 documents, tab switching, scrolling a decorated 900 KB file, a 10 MB file, a 1 MB line, split views (WebView only), a terminal flood, a streamed AI answer, language-server diagnostics and idle shutdown. `apps/desktop-web/scripts/workloads.py` generates the folder, runs each workload in a fresh process, samples process-tree memory and CPU, and answers the AI confirmation as a person would:

```sh
DISPLAY=:99 python3 apps/desktop-web/scripts/workloads.py --runs 3 \
  --app egui=target/release/sorite --app web=apps/desktop-web/src-tauri/target/release/sorite-web \
  --fake-lsp target/debug/ide-fake-lsp --out results.json
```

Linux only (`/proc`, `xdotool`). Results and method: [Phase 2.5 migration, task 013](../roadmap/phase-2-5-migration.md#013--performance-and-parity).

## Rules

- Report hardware, OS, build mode, renderer, sample count, warm or cold, and which language servers ran.
- Report medians and p95 (and max for latency); a single number hides variance.
- Compare before and after on the same machine in the same session.
- Never estimate a number you did not measure. If a target is missed, publish the measurement and open a ticket.
- Memory figures include child processes. Prefer PSS on Linux; RSS double-counts shared libraries.
- For the WebView candidate on Windows, macOS and GPU Linux, follow [native-platform benchmarks](native-benchmarks.md).
