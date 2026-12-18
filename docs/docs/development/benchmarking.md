---
title: Benchmarking
---

# Benchmarking

Two tools produce the numbers on the [performance page](../performance.md). Always use release builds and record the environment.

## Core benchmarks: `sorite-perf`

```sh
cargo build --release --workspace --bins
target/release/sorite-perf --iterations 30            # table
target/release/sorite-perf --iterations 30 --json     # machine-readable
target/release/sorite-perf --rust-analyzer            # also start the real rust-analyzer
target/release/sorite-perf --extension-baseline       # extension management baseline (EM-001): start, first use, disable, cycles
```

It generates a deterministic sample workspace (500 small Rust/TypeScript files in 20 directories, 100 KB, 900 KB and 2 MB files, a 1 MB text file, excluded build directories) in a temporary directory and measures: session + workspace open, file open by size and language, typing/backspace/undo per keystroke (including the share spent re-parsing), typing that produces invalid code, the per-frame work of drawing 60 lines of another document, caret movement, language-service activation, and process-tree memory at several points.

Real repositories: `target/release/sorite-perf --corpus DIR …` runs the dogfooding workflows on one checked-out repository; `tools/perf/corpus.py` fetches the pinned corpus and runs every entry ([dogfooding corpus](./dogfooding.md)).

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
