---
title: Phase 4H validation
---

# Phase 4H validation ledger

What each package of [Phase 4H](./phase-4h.md) changed, how it was checked and what is still open. Figures are advisory: no build fails because of one.

## P4H-001: method, workloads and the baseline after Phase 4 {#p4h-001}

Done on 2026-12-27. Nothing in the product was optimised or changed.

### What there is now {#p4h-001-what}

- **One tool for every workload**, [`tools/perf/bench.py`](../development/benchmarking.md#bench). It runs builds in turns, keeps every raw figure with the conditions, and says how far a figure varies by itself.
- **46 workloads** in `tools/perf/workloads.toml`, for every area the phase names. 41 can be measured. The other five say why nothing measures them here and which package takes them.
- **New measurements** in `sorite-perf`: indexing, search, version control and packages in a copy of a repository (`--operations`).
- **The baseline** of `d2f7ee80`, with raw data, and four older builds beside it.

Changed: `tools/perf/{bench.py,workloads.toml}`, `tools/perf/src/{main,corpus,operations_workload}.rs`, `apps/desktop-web/scripts/workloads.py`, `tools/ci/test_bench.py`, the pages [benchmarking](../development/benchmarking.md) and [performance](../performance.md).

### Conditions {#p4h-001-conditions}

Development VM: 4 cores of an Intel Xeon, 15.7 GiB, Linux 6.18, a virtual X11 display of 1280 × 800, no graphics card, so the picture is drawn by the processor (llvmpipe). Release builds; the window's program is `d2f7ee80`. `sorite-perf` of the baseline is the one of this package, on the same product code. Nothing else ran. The result files name `516653fd`, the checkout that held the scripts; the builds are named and hashed beside it.

### Against the acceptance of Phase 4 {#p4h-001-compare}

Three builds in turns, ten rounds. Medians. *Clear* means the same direction in at least nine rounds. Raw data: `data/phase-4h-001-compare.json`.

| Figure | Phase 3 `b2cf944c` | DS-008 `0b3d883a` | Now `d2f7ee80` | Since DS-008 |
|---|---|---|---|---|
| Start until usable | 113.7 ms | 116.8 ms | 118.1 ms | +1.6 ms, clear |
| Interface work for each key, 100 KB file | 1.29 ms | 1.38 ms | 1.39 ms | same |
| Typing in a line of 1 MB | 14.3 ms | 14.8 ms | 14.3 ms | same |
| Switching between open files | 8.5 ms | 9.2 ms | 8.8 ms | same |
| Scrolling a page of a 900 KB file | 8.9 ms | 9.8 ms | 10.0 ms | same |
| Opening one of 50 files | 16.4 ms | 17.8 ms | 17.7 ms | same |
| Switching the folder | 7.0 ms | 12.9 ms | 13.6 ms | same |
| Processor time of 200,000 lines of terminal output | 0.55 s | 0.82 s | 0.81 s | same |
| Core: new session and folder | 3.8 ms | 4.8 ms | **7.0 ms** | **+2.3 ms, clear** |
| Core: opening a 100 KB Rust file | 0.19 ms | 0.67 ms | 0.69 ms | same |
| Core: opening a 900 KB Rust file | 1.8 ms | 2.9 ms | 2.8 ms | same |
| Core: start of the pretend language server | 9.8 ms | 29.6 ms | 30.7 ms | same |

- **Since the acceptance** only opening a folder is slower. The likely cause, not shown yet: the descriptions of the bundled extensions, which are read again for every session, grew by about 960 lines with the container files and the Docker provider.
- **Terminal output** itself is not slower. The symbol index is built at the same moment, and the processor time for each kind of thread shows it. Typing does not do more work for each key either.
- **Indexing gives way** to input in an editor only, and every batch starts new threads.
- **The older pair of EM-016**, `1f90c9d7` and `ef92b1c5`: first interface 57.9 to 80.0 ms, first frame 88.4 to 109.7 ms, session and folder 2.8 to 4.1 ms, interface work for each key 0.47 to 1.42 ms. All clear, and of the size measured at the time.

### Memory {#p4h-001-memory}

PSS in MiB, medians of ten rounds in turns. They vary by 1 % at most. Raw data: `data/phase-4h-001-memory.json`, `-idle-pair.json`, `-em-pair.json`.

| State | Phase 3 | DS-008 | Now |
|---|---|---|---|
| One small file, no folder | 141 | 160 | 161 |
| of which pages of the program | 47 | 61 | 62 |
| of which heap | 39 | 44 | 45 |
| of which libraries, mostly the renderer's | 52 | 52 | 52 |
| A folder open, idle | 143 | 199 | 200 |
| After 200,000 lines of terminal output | 157 | 216 | 216 |
| 50 files open | 164 | 220 | 221 |

**When it came**, from the two older pairs:

| Between | Small file, no folder | Folder open, idle |
|---|---|---|
| EM-006 `1f90c9d7` and EM-016 `ef92b1c5` | 118 to 152: program +21, heap +12 | EM-006 has no such workload; EM-016: 191 |
| AG-001 `aa3c4b68` and P4-022 `ab353cfe` | 139 to 151: program +6, heap +5 | **143 to 189** |

- **With a folder** 46 of the 57 MiB since Phase 3 came between AG-001 and P4-022. That is the stretch with the index store, the symbol index, the project models and the inspections (P4-003 to P4-022). [An earlier test](./phase-4-validation.md#p4-043-measurements) gave free memory back in the running window and took 40 MiB off, so most of it is used while the folder is read and stays with the process.
- **Without a folder** the 6 MiB that were to be explained are 11 when the program is read the same way each time. 6 are pages of the program. The other 5 are **no data that is kept**: with a single allocation arena both builds have the same heap, 37.8 and 37.9 MiB (three runs each). P4-004 added a thread, and the C library gives a new thread its own area. With one arena today's build has 41.2 MiB, so about 3 MiB of what is there today really were added after P4-022.
- **The program:** pages of the file that were used once. They are shared, and the system can drop them. File size is a separate figure ([baseline](#p4h-001-baseline)).

### Baseline {#p4h-001-baseline}

Medians of five runs, with their spread (`±`, half the distance between the quartiles). A selection; every figure is in `data/phase-4h-001-baseline.json`:

```sh
python3 tools/perf/bench.py summary docs/docs/roadmap/data/phase-4h-001-baseline.json --only monorepo
```

| Window | Figure |
|---|---|
| Start until usable, warm / cold | 110 ms (±1 %) / 208 ms (±1 %) |
| Interface work for each key, 100 KB file: median, p95 | 1.4 ms, 1.6 ms |
| Opening a 10 MB file / a 50 MB file | 56 ms / 159 ms |
| Typing in a 10 MB file / in a line of 1 MB | 7.3 ms / 13.1 ms |
| Typing with ten carets / in two views of one file | 7.9 ms / 9.7 ms |
| Showing a tool window | 5.9 ms (±2 %) |
| Searching the folder, in the window | 18.7 ms (±4 %) |
| Opening a conversation of 10,000 messages | 8.3 ms (±6 %) |
| A change until its errors show, pretend language server | 11.6 ms (±2 %) |
| Ten seconds idle with a folder: processor time | 0.17 s, nearly all for drawing in software |
| Two windows on two folders, memory together | 271 MiB (±2 %) |
| Program on disk: with debug information / without | 403 MiB / 95 MiB |

| Real project, core only | Open | First file | Text search | Memory idle |
|---|---|---|---|---|
| Apache Arrow (large, many languages) | 12.4 ms | 84 ms | 165 ms | 134 MiB |
| Sorite (Rust workspace) | 11.3 ms | 87 ms | 133 ms | 111 MiB |
| Newtonsoft.Json (.NET) | 11.2 ms | 73 ms | 50 ms | 85 MiB |
| Commons Lang (Java, Maven) | 10.8 ms | 29 ms | 41 ms | 81 MiB |
| nlohmann/json (C++) | 11.5 ms | 99 ms | 59 ms | 99 MiB |
| Express (JavaScript) | 10.9 ms | 15 ms | 9 ms | 48 MiB |

| Work in a project | Figure |
|---|---|
| First index: Arrow / 200 files beside 2,000 installed packages | 3.8 s, 954 files a second / 29 ms |
| A changed file until it is indexed | 104 ms, of which 100 are a wait on purpose |
| All uses of a name in Arrow | 407 ms |
| Packages of a project with 2,000 installed | 14 ms (±5 %) |
| 50,000 commits: first page of history / who changed each line | 248 ms / 662 ms |
| rust-analyzer on ripgrep: until it finds symbols / uses / rename until the changes show | 3.0 s (0.5 to 3.0) / 27 ms / 22 ms |
| Memory of rust-analyzer and Sorite there | 1,002 and 72 MiB |
| Memory of Pyright and Sorite on Flask | 217 and 50 MiB |

**Not run:** the workload of several language servers at once and the large .NET solution. The .NET SDK is not installed on this machine, and that solution is not fetched. Package changes, decompilation, hours of use, the two WebView builds and physical machines have their reason in `workloads.toml`.

### Which package takes what {#p4h-001-findings}

| Finding | Package |
|---|---|
| Session and folder +2.3 ms since DS-008; start of the language server; switching the folder | [P4H-004](./phase-4h.md#packages) |
| Free memory that stays with the process after indexing | P4H-006, with its own approval for anything `unsafe` |
| A new set of threads for each batch of the index; giving way to more than input in an editor; the second syntax tree of an open file; indexing beside terminal output | P4H-009 |
| 80 to 90 MiB after an agent listed and searched files | P4H-006 and P4H-011 |
| Size of the program and its pages in memory | P4H-012 |
| 52 MiB of libraries of the software renderer | P4H-016 and physical machines |

### Decisions {#p4h-001-decisions}

- **The program's file is read whole before every run that is not cold.** The same build showed 54 or 70 MiB of program pages, depending on how the system had read its file. The first memory table of this package was wrong because of that and was taken again.
- **A difference is called clear when nine of ten rounds agree**, not when two medians differ. About one figure in 50 does so by chance.
- **Workloads of the acceptance stay as they were**, under the set `compare`, with both builds as named baselines.
- **The peak of `sorite-perf` itself is not compared between builds**: the tool does more today than in Phase 3.

### Requirement to evidence {#p4h-001-trace}

| Requirement | Evidence |
|---|---|
| Every workload has a script, a pin and a run, or a reason | `workloads.toml`; [baseline](#p4h-001-baseline); `test_bench.py` refuses an entry without either |
| Variation is quantified | `±` in every table, from the raw samples |
| Own processes apart from external ones | `peak_own` and `peak_tree`, processor time for each kind of thread |
| Result schema: commit, profile, system, hardware, renderer, configuration, raw samples | The head of each data file |
| Self-tests on tiny data in the fast tier | `tools/ci/test_bench.py`, 11 tests |
| At least ten rounds in turns for a comparison | `compare`, `memory` and both older pairs |
| Regressions of EM-016 as workloads | [The pair `1f90c9d7` and `ef92b1c5`](#p4h-001-memory) |
| The 6 MiB between AG-001 and P4-022 | [The pair `aa3c4b68` and `ab353cfe`](#p4h-001-memory) |
| The two builds of Phase 3 039 | Entry `webview_039`, taken by P4H-008 |

### Unified interface {#p4h-001-ui}

No view changed. The baseline holds the measures the [unified interface](./unified-ui.md) asks for: start, idle memory, memory with other programs, typing, panels, navigation in a large folder, search, processor time when idle and while indexing. The [figures of UI-001](./unified-ui-validation.md#ui-001-baseline) come from another session of the machine and another tool, so they are not subtracted from these.

### Sorite used for this work {#p4h-001-cli}

Session 36 of the [persistent CLI](./phase-4-validation.md#persistent-cli): 10 calls, 2 refused. The question was who tells the indexer that somebody is typing. rust-analyzer needed about 197 s before the file could be asked about, over five waiting calls. After that `references` answered in 0.4 s and two text searches in 0.7 and 0.8 s. The two refusals were positions that held no name. They led to the finding that indexing gives way to input in an editor and to nothing else. The waiting is the cold readiness that P4H-004 takes. No saving of time or tokens is claimed.

### Not verified {#p4h-001-limits}

- One virtual machine without a graphics card. Physical machines, Windows and macOS: P4H-003 and FINAL-000.
- Memory of the graphics driver is that of a software renderer.
- The largest variation is in the first file of a project (up to ±29 %): it is opened while the index is built. The time until rust-analyzer is ready varies as much.
- Five runs for the baseline are enough to know the size of a figure. A comparison needs ten.
- The figures of 2.5H and of Phase 3 039 come from other sessions of the machine and are not subtracted from these.
