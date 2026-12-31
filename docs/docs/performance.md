---
title: Performance baseline
---

# Performance baseline

The first section is the state after Phase 4H, the second the baseline after Phase 4. The sections after it are the first measured numbers, those of the MVP, kept as they were. They are a baseline for regressions, not a benchmark against other editors. Methods are in [benchmarking](./development/benchmarking.md).

:::note[Names as recorded]

These measurements were taken before the 2026-12-17 rename and keep the names of the time: `axiom` is today's `sorite` executable, `axiom-perf` is `sorite-perf`, and `AXIOM_DEBUG_REPAINT` is `SORITE_DEBUG_REPAINT`.

:::

:::warning[Read the environment before the numbers]

All measurements ran on a 4-vCPU cloud VM with **no GPU**: the window was rendered by Mesa's software rasterizer (llvmpipe) under Xvfb. Software rendering adds memory and CPU that a GPU driver would not, and frame *presentation* latency was not measured. Results on desktop hardware will differ and still need to be collected.

:::

## After Phase 4H (2026-12-31) {#phase-4h}

The same machine and the same steps, both programs in turns on one day: `53e90d4e` against the code that Phase 4 was accepted with. Everything measured, also what got slower: [Phase 4H assessment](./roadmap/phase-4h-validation.md#p4h-017-compare).

| | After Phase 4 | After Phase 4H |
|---|---|---|
| Start until usable, warm | 115 ms | 108 ms |
| Start until usable, nothing of it in memory | 240 ms | 183 ms |
| Interface work for each key, 100 KB file | 1.4 ms | 1.2 ms |
| A key in a line of 1 MB | 14.6 ms | 6.8 ms |
| Switching between open files | 8.1 ms | 8.0 ms |
| 200,000 lines in the terminal | 225 ms | 172 ms |
| Memory, one small file | 161 MiB | 140 MiB |
| Memory, a folder open, idle | 200 MiB | 147 MiB |
| Memory, 50 files open | 221 MiB | 178 MiB |
| A large project for the first time, until everything is indexed (Apache Arrow) | 6 s | 15 s, with the search index |

## Baseline after Phase 4 (2026-12-27) {#phase-4}

Development VM with 4 cores and no graphics card, release build of `d2f7ee80`. Every figure, its spread and what it is compared with: [Phase 4H ledger](./roadmap/phase-4h-validation.md#p4h-001-baseline). How it is measured: [`bench.py`](./development/benchmarking.md#bench).

| | Now | End of Phase 3 |
|---|---|---|
| Start until usable, warm | 118 ms | 114 ms |
| Interface work for each key, 100 KB file | 1.4 ms | 1.3 ms |
| Switching between open files | 8.8 ms | 8.5 ms |
| Memory, one small file | 161 MiB | 141 MiB |
| Memory, a folder open, idle | 200 MiB | 143 MiB |
| Memory, 50 files open | 221 MiB | 164 MiB |

Advisory: no figure fails a build. [Where the memory comes from](./roadmap/phase-4h-validation.md#p4h-001-memory).

Start and readiness after P4H-004, same machine: usable after 110 ms (before: 124), and 197 ms after the system forgot every file (before: 216). [Where the time goes, and how long each language server needs until its answers are complete](./roadmap/phase-4h-validation.md#p4h-004).

Language servers and builds after P4H-010, same machine: rust-analyzer on Sorite's own source is ready after 13 s alone and 24 s beside four builds (before: 58 s), and takes 4.1 GiB, 2.1 GiB when it [reads less ahead](./languages/rust.md#less-memory). [All figures](./roadmap/phase-4h-validation.md#p4h-010).

The smaller program after P4H-012, same machine: 102 MB (before: 433), 136 MiB of memory with one small file (before: 169), usable 160 ms after the system forgot every file (before: 186). [What changed](./roadmap/phase-4h-validation.md#p4h-012).

## What Sorite keeps {#kept}

Every list and cache that lives as long as the window was read through on 2026-12-29 ([P4H-011](./roadmap/phase-4h-validation.md#p4h-011)). These are the ones that hold content. What is made again from files or settings is not in the table.

| Kept | For each | Limit | When it is full |
|---|---|---|---|
| **Undo** | file | 10,000 steps, 64 MiB of text | The oldest steps go, never the newest |
| Syntax trees | window | 256 KB of source, and always the four files used last | The one not used for longest; the colours stay |
| Embedded code: colours | syntax worker | 256 pieces | The half not used for longest |
| Embedded code: problems | file / window | 64 / 256 results | More are not kept |
| Lines drawn | editor | What the last pictures showed | The rest goes after each picture |
| Decorations: where a scan can go on | window | 128 | The one not used for longest |
| Folding, meaning of a line | file | 4,096 / 1,024 lines | Emptied, made again |
| **Index** | folder set | 4 MiB of pages | Older pages go |
| Problems | window | 1,000 files, 1,000 each | More are not kept, and said |
| Task runs | window | 20, each 1 MiB of output for a stream and 2,000 results | The oldest run goes; output keeps its end |
| Terminals | window | 4, each 5,000 lines | The oldest lines go |
| Output | window | 64 channels, 2,000 lines or 512 KiB each | The oldest lines go |
| Notifications | window | 500 | The oldest go |
| Coverage | window | 4 runs | The oldest goes |
| Program history (resource monitor) | window | 900 points a program, 8 ended programs, 8 MiB | The oldest go |
| HTTP exchanges | window | 50, 48 MiB | The oldest finished ones; older bodies are cut to 1 MiB |
| Conversations read from disk | conversation / window | 4 / 16 MiB | The part not used for longest |
| Agents & Skills | its page | 8 MiB | The rest is not listed, and said |
| Version history | window | 4 lists of 5,000, 32 details, 8 annotations | The oldest goes |
| Service trees | connection / window | 20,000 / 100,000 entries | Lists not shown go first |
| Icon packs | window | 1 MiB of tables, 2 MiB of pictures | The picture not used for longest |
| File icons | window | 4,096 paths | Emptied, made again |
| Schemas | window | 32 | Emptied, read again |
| Predictions, artifact listings | window | 8 each | The oldest goes |
| Ignore rules | Git | 16,384 folders | Emptied, read again |

**When it goes.** What belongs to a file goes when the file closes. What belongs to a folder goes when the folder closes. The page of Agents & Skills lets go when it closes, what was kept for an outside agent when its run ends, and icon packs when another one is chosen. On Linux freed memory is back with the system after about a second ([ADR 0119](./adr/0119-jemalloc-on-linux.md)).

**When memory is short** (read on Linux only), indexing pauses and language servers of files that are not on show end ([limits elsewhere](./roadmap/phase-4h-validation.md#p4h-009-signals)). The lists above do not shrink: together they are small beside a language server.

| Kept on disk | Limit | When it goes |
|---|---|---|
| Local history | 30 days, 50 copies a file, 256 MiB in all ([settings](./guides/settings.md)) | The oldest first |
| Conversations | 2,000, 64 MiB each, 1 GiB in all | A new one is refused, and said |
| Test history | 50 runs, 20 with coverage, 32 MiB | The oldest first |
| Recorded profiles | 32, for 30 days unless set otherwise | The oldest first |
| Downloads of tools | Those of installed tools | Others after 30 days, or **Delete Downloads** |
| Index | One for each set of folders | After 60 days in which no window opened those folders, or **Invalidate Caches** |

## Results by class of machine {#hardware}

**No result comes from a physical machine yet.** Everything else on this page is from one virtual machine without a graphics card. A result is only compared within its class, and one class never stands for another.

| Class | Machines | Status |
|---|---|---|
| `windows-x64-physical` | none | Outstanding, the kit is ready |
| `macos-arm64-physical` | none | Outstanding, the kit is ready |
| `macos-x64-physical` | none | Outstanding, the kit is ready |
| `linux-x64-physical` | none | Outstanding, the kit is ready |

[Measure your own machine](./development/native-benchmarks.md#own-machine) with one command. The physical runs belong to the final qualification ([ADR 0098](./adr/0098-verification-policy-and-frontend-roles.md)); a result that comes earlier is welcome and is kept.

## Environment

| | |
|---|---|
| Date | 2026-12-05, commit on branch `claude/lucid-mendel-mgi96w` |
| CPU / RAM | Intel Xeon @ 2.30 GHz, 4 vCPUs / 16 GiB |
| OS | Ubuntu 24.04, Linux 6.18 (VM) |
| Display | Xvfb 1440×900×24, Mesa llvmpipe (OpenGL, software) |
| Build | `--release` (thin LTO, `codegen-units = 1`), Rust 1.97.0 |
| Language servers | none unless stated; rust-analyzer 1.97.0 where stated |

## Targets and status

| Provisional target | Measured | Status |
|---|---|---|
| Warm startup to a usable window < 1 s | 99 ms median to first presented frame (n = 10); 198 ms on the first run after dropping the page cache | Met in this environment |
| Idle memory before language servers < 150–200 MiB | 123 MiB RSS / 117 MiB PSS, one process, one file open | Met here (includes software renderer) |
| Typing within a 60 Hz frame (16.7 ms) | Frame CPU p95 ≤ 10.3 ms, max ≤ 13.3 ms on files up to 900 KB | Met for CPU time; presentation not measured |
| No language servers at launch | 0 server processes after opening a folder and files in an untrusted folder | Met (also covered by tests) |
| No unbounded background work | No indexing exists; parsing is incremental on one worker with bounded mailboxes; file work uses a bounded pool; idle window draws 0 frames | Met |

## Desktop application

**Startup** (`--perf-startup`, `demo/src/main.rs`, restricted folder, n = 10):

| Metric | First run (cold cache) | Warm median | Warm min |
|---|---|---|---|
| UI built | 159 ms | 71 ms | 67 ms |
| First frame presented | 198 ms | 99 ms | 93 ms |

**Idle**: after startup animations finish (~0.4 s) the window draws **no frames** until something happens, so idle CPU is zero (verified with `AXIOM_DEBUG_REPAINT`).

**Memory** (`--perf-idle-memory`, one Rust file open):

| Scenario | Processes | RSS | PSS |
|---|---|---|---|
| Restricted folder, 5 s idle | axiom | 123 MiB | 117 MiB |
| Trusted folder, 30 s idle | axiom | 123 MiB | 117 MiB |
| | rust-analyzer | 577 MiB | 566 MiB |
| | rust-analyzer proc-macro server | 26 MiB | 15 MiB |
| | **total** | **726 MiB** | **699 MiB** |

rust-analyzer dominates as soon as semantic features are on, even for a ten-line crate (it loads the standard library). This is why servers start lazily, only in trusted folders, and stop after an idle grace period, and why the status bar shows the whole process tree.

**Typing** (`--perf-typing 300`, one keystroke per frame at the start of the file, i.e. while the code is invalid; three runs each):

| File | Frame CPU median | p95 | max |
|---|---|---|---|
| 100 KB Rust (4 118 lines) | 1.8–2.2 ms | 8.3–8.7 ms | 9.2–11.2 ms |
| 900 KB Rust (36 709 lines) | 5.3–7.4 ms | 8.9–10.3 ms | 10.7–13.3 ms |
| 100 KB Rust, *before* the 6 ms keystroke parse budget | 2.9–3.1 ms | 21.8–24.6 ms | 28.9–42.1 ms |

The last row is why the [keystroke parse budget](./architecture/lazy-loading.md#syntax-analysis-limits) exists: Tree-sitter error recovery occasionally took over 20 ms.

## Core (`axiom-perf`, n = 30)

| Scenario | Median | p95 | Max |
|---|---|---|---|
| Create session + open workspace (500-file sample) | 0.17 ms | 0.44 ms | 0.60 ms |
| Open 2 KB Rust file | 0.28 ms | 0.37 ms | 0.47 ms |
| Open 100 KB Rust / TypeScript file | 13.6 / 12.0 ms | 14.8 / 12.5 ms | 19.0 / 12.6 ms |
| Open 900 KB Rust file (full parse) | 113 ms | 146 ms | 151 ms |
| Open 2 MB file (over syntax limit, plain) | 2.6 ms | 2.7 ms | 7.8 ms |
| Open 1 MB plain text | 1.3 ms | 1.3 ms | 1.5 ms |
| Keystroke in 100 KB Rust (n = 500) | 0.21 ms | 0.23 ms | 0.54 ms |
| Keystroke in 900 KB Rust (n = 500) | 3.5 ms | 3.7 ms | 6.7 ms |
| Keystroke in 2 MB file (no syntax) | 0.002 ms | 0.002 ms | 0.05 ms |
| Spans + decorations for 60 visible lines, alternating documents (n = 210) | 0.20 ms | 0.30 ms | 0.34 ms |
| Fake language server: open document → running (n = 10) | 1.7 ms | 2.1 ms | 2.1 ms |
| rust-analyzer: open document → initialised (n = 1) | 35 ms | — | — |

Almost all of the keystroke cost is the incremental Tree-sitter reparse (0.19 of 0.21 ms at 100 KB; 3.3 of 3.5 ms at 900 KB).

**Memory of the benchmark process** (no UI, no renderer):

| Point | RSS | PSS |
|---|---|---|
| Before creating a session | 5.6 MiB | 4.2 MiB |
| Workspace open, no documents | 7.0 MiB | 5.7 MiB |
| + small/medium files and 1 MB text (fresh) | 19.3 MiB | 18.0 MiB |
| + one 900 KB Rust file with syntax tree | 56.1 MiB | 54.7 MiB |
| + one 2 MB file without syntax | 62.0 MiB | 60.7 MiB |
| after closing them | 56.2 MiB | 54.8 MiB |

A syntax tree costs roughly 40 bytes per source byte, which set the 1 MiB syntax limit. Since [P4H-007](./roadmap/phase-4h-validation.md#p4h-007-trees) trees are kept for 256 KB of text and always for the four files used last. Closing documents frees memory to the allocator, but glibc keeps the pages, so RSS does not fall. On Linux the native app has its own allocator since [ADR 0119](./adr/0119-jemalloc-on-linux.md), which gives them back after a second.

## Polyglot (Phase 2)

Measured on 2026-12-06 with `axiom-perf --polyglot fixtures/polyglot --iterations 20` (release build) on the same kind of VM as above, plus the desktop hooks under Xvfb. These numbers are advisory: nothing in CI or release compares against them.

**Workload and scope.** The committed polyglot fixture: a two-crate Cargo workspace, a three-project .NET solution, a src-layout Python package. Each language is measured alone in a fresh copy (open one file, wait for its server, type during activation, let it settle for 15 s, let it stop after a 2 s idle grace, reopen), then all three together. Memory is the whole process tree (Sorite plus every server it owns), RSS and PSS from `/proc`. Activation is "open file to server running", which is the handshake, not indexing finished. Single-sample rows were measured once per run; two full runs agreed within the spread noted.

**Tools.** rust-analyzer 1.97.0, csharp-ls 0.28.0 on .NET SDK 10.0.115, Pyright 1.1.414 on Python 3.13, lldb-dap 18.1.3, debugpy 1.8.22. netcoredbg could not be installed, so the C# debugger is not measured.

| Scenario | n | Median | p95 / max |
|---|---|---|---|
| Open the folder and discover all projects | 5 | 2.6 ms | 3.2 ms |
| Rust: open to server running | 1 | 1.6 s | — |
| C#: open to server running | 1 | 2.2 s (5.8 s in the first run, cold NuGet and SDK caches) | — |
| Python: open to server running | 1 | 0.24 s | — |
| Keystroke handled while a server starts (Rust / C# / Python) | 99 / 134 / 15 | 0.028 / 0.033 / 0.026 ms | 0.38 / 0.18 / 0.04 ms max |
| Idle shutdown after the 2 s grace (each language) | 1 | 2.03–2.14 s | — |
| Reactivation, open to running (Rust / C# / Python) | 1 | 41 ms / 0.76 s / 0.22 s | — |
| Debugger step over, stop to stop (lldb-dap / debugpy) | 6 | 5.7 ms / 179 ms | 8.9 / 183 ms |
| Prediction, stop to shown (lldb-dap / debugpy) | 7 | 8.0 ms / 223 ms | 30 / 228 ms |
| AI: prepare selection context | 20 | 0.075 ms | 0.10 ms |
| AI: send to first chunk, loopback server | 20 | 1.3 ms | 1.4 ms |
| AI: 200-chunk answer, send to done, loopback | 20 | 4.9 ms | 6.1 ms |
| Keystroke handled while an answer streams | 103 | 0.043 ms | 0.081 ms max |
| AI cancel to terminal event | 10 | 0.082 ms | 0.089 ms |

The debugger rows are mostly the adapters' own time: debugpy answers a step in about 180 ms, and the prediction waits for the stop's stack and variables before Sorite's interpreter runs (well under 1 ms of the total). AI rows use a local server that answers at once, so they are Sorite's overhead only, without network or inference.

**Memory (process tree, settled):**

| State | Processes | RSS | PSS |
|---|---|---|---|
| Folder open, projects discovered, no server | 1 | 8.2 MiB | 6.6 MiB |
| Rust file open, rust-analyzer settled | 3 | 617 MiB | 594 MiB |
| C# file open, csharp-ls settled | 2 | 266 MiB | 258 MiB |
| Python file open, Pyright settled | 3 | 125 MiB | 119 MiB |
| After idle shutdown (Rust / C# / Python) | 1 | 12 / 21 / 14 MiB | 10 / 19 / 12 MiB |
| All three open | 6 | 1001 MiB | 966 MiB |
| All three, AI used, then idle | 6 | 1003 MiB | 968 MiB |

Language servers are 97 % of the mixed footprint; the AI service adds under 2 MiB. Nothing starts before a file of that language is opened in a trusted folder, and an idle server's memory is returned when it stops.

**Desktop startup and idle against the Phase 2 baseline** (`--perf-startup` and `--perf-idle-memory 10` on `rust/calc/src/lib.rs` of an untrusted copy of the fixture, fresh settings folder, Xvfb with llvmpipe; one cold run after dropping the page cache, then 10 warm runs; both release builds made in the same session):

| Build | Cold: UI built / first frame | Warm median: UI built / first frame (max) | Warm PSS | Idle after 10 s (PSS) |
|---|---|---|---|---|
| Baseline `b9d76b89` | 219 / 298 ms | 91 / 124 ms (133 ms) | 118 MiB | 118 MiB, 1 process |
| Phase 2 (this branch) | 334 / 420 ms | 66 / 103 ms (120 ms) | 121 MiB | 121 MiB, 1 process |

Warm startup is about 20 ms faster than the baseline and uses about 3 MiB more. The cold run is a single sample and slower (the binary grew from 94 MiB to 125 MiB); it should be repeated on real hardware before reading anything into it. Neither build starts a server or adapter in an untrusted folder.

## Findings turned into tickets

- Opening a file near the syntax limit blocked the UI for about 0.1 s (initial parse on the UI thread). Phase 2 task 005 moved reading and parsing to the background and syntax workers; re-measured in the [hardening spot check](#hardening-spot-check-2026-12-06) (2.3 ms on the UI thread to open 900 KB).
- Files over 1 MiB lose highlighting; background or viewport-limited parsing would lift the limit.
- Memory freed after closing documents is not returned to the OS.
- No measurements yet on macOS, Windows or real GPUs.

See the [backlog](./roadmap/backlog.md).

## Release assessments

Performance budgets are engineering targets, not automated acceptance thresholds. Prepare a human-reviewed assessment before release. Benchmark results and benchmark job status must not block merges, CI, deployments or releases. See the [testing and CI strategy](./testing/ci-strategy.md).

## Hardening spot check (2026-12-06)

Re-measured after the Phase 2 hardening changes (task 009) in the same kind of container, release build, Xvfb with llvmpipe. Advisory only; nothing in CI or release compares against these numbers. macOS and Windows were not measured.

| Measurement | n | Result |
|---|---|---|
| Desktop first frame presented, first run / warm runs | 1 / 5 | 463.5 ms / 89.5–114.3 ms |
| Desktop UI built, warm runs | 5 | 58–80 ms |
| Desktop idle with one file open, RSS | 4 | 122–127 MiB; frames stop after start-up (same count after 2 s and 8 s idle) |
| `axiom-perf`: agent `list_files` / no-match `search_text` (median) | 30 | 0.96 ms / 22.6 ms |
| `axiom-perf`: open 900 KB Rust file, keystroke reparse (median) | 30 | 2.3 ms / 5.7 ms |
| `axiom-perf`: fake language server, open to running (median) | 30 | 3.7 ms |
| Core RSS: sample files open / after agent listing and search | 1 | 22.8 MiB / about 70 MiB (one-time, not growing over 3–90 iterations) |
| Release binaries: `axiom` / `axiom-perf` | — | 131.5 MB / 60.9 MB (with debug info) |

The 900 KB open is now measured to the document being usable; its full parse runs on the syntax worker, so it is not comparable with the 113 ms row above. The first-run startup was not preceded by dropping the page cache, so it is a first run in this container, not a controlled cold start.

