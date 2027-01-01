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
| The two builds of Phase 3 039 | Entry `webview_039`; not measured again, see [P4H-008](#p4h-008-limits) |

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

## P4H-002: keeping performance visible {#p4h-002}

Done on 2026-12-27. No product code changed, only its measurement workloads.

### What there is now {#p4h-002-what}

- **A report against the last milestone.** `bench.py report` names a figure when the difference repeats in nine of ten rounds, is larger than what the figure varies by itself, and is over its [allowance](../development/benchmarking.md#milestones). Everything else is counted in one line. The first milestone is `a42dcda8`, the baseline of P4H-001.
- **A weekly job**, also by hand (`performance` in `ci.yml`): both builds in turns on one runner, raw figures and report kept for 90 days. It is not part of **CI result**, and a figure cannot fail it.
- **A check that counts**, which may fail a build: after twelve rounds of work in a project that is then left, Sorite holds no more open files, threads and programs than after the first three.
- **[A procedure](../development/benchmarking.md#flagged)** for a figure that was named, before it is accepted.
- **Five workloads** the plan asked for: a project tree of 5,000 files, Search Everywhere over them, a flood of notifications, changing the theme, and icon packs.

Changed: `tools/perf/{bench.py,budgets.toml,milestone.toml,workloads.toml}`, `tools/perf/src/{main,appearance_workload}.rs`, `apps/desktop/src/perf_workloads.rs`, `apps/desktop-web/scripts/workloads.py`, `crates/ide-core/tests/{returns_to_rest,soak}.rs` and `tests_support/held.rs`, `.github/workflows/ci.yml`, `tools/ci/{test_bench.py,test-tiers.toml}`, the pages [benchmarking](../development/benchmarking.md) and [CI strategy](../testing/ci-strategy.md).

### What the report says about today {#p4h-002-first}

The comparison of [P4H-001](#p4h-001-compare) holds 323 figures of DS-008 and of `d2f7ee80`. The report names one thing: **opening a folder**, in the core alone (4.8 to 7.0 ms), in Arrow (11.4 to 13.5 ms) and in Sorite (10.6 to 12.5 ms). P4H-004 takes it.

### The new workloads {#p4h-002-new}

Medians of five runs of this commit on the VM of [P4H-001](#p4h-001-conditions). Raw data: `data/phase-4h-002-new-workloads.json`.

| Workload | Figure |
|---|---|
| Project tree, 5,000 files in 50 folders | All folders open after 20 ms; a step down the tree 5.0 ms (±1 %), p95 5.9 ms |
| Search Everywhere over 5,000 files | First list 22 ms; each letter 12.7 ms (±2 %), p95 14.1 ms |
| 600 notifications while typing | A key 6.5 ms, p95 7.7 ms; the list of them opens in 9.1 ms |
| Changing the theme over a 900 KB file | 11.3 ms (±3 %) |
| Icon pack with 1,000 files: until its tables answer | 3.8 ms |
| What an item is and its icon, for each row | 1.4 µs, the same with Sorite's own icons |
| Drawing one icon of a pack, 32 pixels, beside the interface | 0.17 ms |
| Switching the pack until 60 rows are drawn | 15 ms |

An icon pack takes more memory than [planned](../architecture/appearance-packs.md#12-performance-budgets): 4.9 MiB instead of 2, of which its tables (0.24 MiB) and at most 512 pictures (2 MiB) are counted. After the return to Sorite's icons both are empty and the process still has the 4.9 MiB. So it is free memory that stays, as with the index: P4H-006, and P4H-011 for the size.

### Decisions {#p4h-002-decisions}

- **Both builds on one machine, never two runs.** Two runners differ more than two builds. The milestone is therefore built and measured again each week, and its programs are kept in the cache.
- **Each build has its own output folder.** While this was written, two checkouts shared one, and Cargo took libraries of the older checkout for the newer. The job would have measured the wrong program.
- **The milestone moves only at an owner checkpoint.** One that moved every week would let a slow drift through.
- **Memory never fails a build.** How much the allocator keeps differs from run to run. Open files, threads and programs do not.
- **The long check of `soak.rs`** had no place in CI. The weekly job runs it for ten minutes.

### Requirement to evidence {#p4h-002-trace}

| Requirement | Evidence |
|---|---|
| Scheduled and on-demand run with raw results | Job `performance` in `ci.yml`; the first run by hand is recorded [below](#p4h-002-ci) |
| Report with distributions, only differences larger than noise | `test_bench.py`: `test_a_known_shift_is_named_and_none_is_not`, `test_noise_is_not_a_finding`, `test_more_each_second_is_better` |
| Advisory budgets for each workload | `budgets.toml`; `test_the_budgets_judge_every_figure`, `test_flagged_figures_never_fail_the_command` |
| Counts return to where they were | `returns_to_rest.rs`: `a_project_that_was_left_holds_nothing`; 15 runs of 15 passed, 14 of them while a release build used every core |
| The check sees a leak | `a_leak_of_each_kind_is_seen`: three open files, a thread and a program held on purpose |
| Bounds of queues and caches | Their own tests beside each; the inventory is P4H-011 |
| Procedure | [Benchmarking](../development/benchmarking.md#flagged) |

### Unified interface {#p4h-002-ui}

No view changed. Switching tool windows and searching were there. The tree, Search Everywhere and notifications are new. A table of many rows has no workload yet, because no view shows one at that size.

### CI {#p4h-002-ci}

Run 52164768168 on `b380d9a0`, started by hand: passed in 84 minutes. Ten rounds against the milestone on one Linux runner. None of 385 figures was clearly worse. Two were judged against a target: start until usable 116 ms (300, met), and the most memory of Sorite's own process with a file open, 161 MiB (150, **over**), which goes to P4H-006.

### Not verified {#p4h-002-limits}

- The schedule starts only from the default branch, so weekly runs begin after a merge to `main`. Two reports in a row by schedule are open until then.
- Textures of icon packs belong to the window and are not in the figures of the pack.
- The check of open files, threads and programs reads `/proc`, so it runs on Linux only.

## P4H-003: measuring a physical machine {#p4h-003}

2026-12-27. The physical runs belong to FINAL-000 since [ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md). This package makes the kit ready and tries it on virtual machines. **No figure here comes from a physical machine.**

- **One command in the development archive**: `python3 measure/kit.py measure`. No source code, compiler or package to install. It takes 73 seconds for one round on the VM, and two minutes for two.
- **One file to share**, shown in full before it is saved.
- **[A way to send and to review it](../development/native-benchmarks.md#send-a-result)**, and [a table by class of machine](../performance.md#hardware).

### What was wrong with the kit {#p4h-003-found}

Its window workloads and its idle memory had never run on Windows or macOS: CI ran only start-up and typing there.

- On **Windows** the workloads could not start. The file that makes the project asked for a value only Unix has, as soon as it was read.
- On **Windows and macOS** the idle memory run printed nothing. Sorite read the process table of Linux only. It now reports its own process through the reader that the Resources window uses there, and every mark of a workload carries memory and processor time. Nobody needs `psutil` any more.
- A person could state `physical` on a virtual machine. The kit now asks the system first.

Changed: `tools/native-frontend/{kit,package_dev_build}.py`, `apps/desktop-web/scripts/workloads.py`, `crates/ide-core/src/metrics.rs` (`own_usage`), `apps/desktop/src/{app,perf_workloads}.rs`, `tools/perf/src/{main,corpus}.rs`, `.github/workflows/ci.yml`, `tools/ci/test_kit.py`, the pages [native benchmarks](../development/native-benchmarks.md) and [performance](../performance.md).

### Decisions {#p4h-003-decisions}

- **The archive grows by about 20 MB**, for the core's measuring program. Without it, indexing and symbols could not be measured on a machine without the source.
- **The same way to measure on every system.** On Linux an outside driver would be more exact, but then its figures could not be set beside those of Windows.
- **The kit's programs are built on their own.** In one build, Cargo would give their optional parts to the Sorite in the archive as well.
- **A name or path is replaced, not only looked for.** A file that still names a path is not saved, and the reviewer's check refuses it again.

### Requirement to evidence {#p4h-003-trace}

| Requirement | Evidence |
|---|---|
| One command from an archive, with the machine's conditions | Run here from an unpacked archive; in CI from each finished archive ([below](#p4h-003-ci)) |
| Start-up, memory, processor use, input, frames, indexing, semantic answers, reclamation | [What it measures](../development/native-benchmarks.md#own-machine); the time from key to screen stays X11 only |
| Sends nothing; no source text; paths hashed; contents listed before saving | `test_kit.py`: `test_paths_and_names_are_not_saved`, `test_the_person_reads_every_condition_before_saving`, `test_nothing_is_saved_without_a_yes` |
| Input from others is bounded | `test_a_file_that_is_not_whole_or_not_clean_is_refused`, `test_text_of_a_sent_file_cannot_steer_the_terminal` |
| Results by class, virtual never as physical | `test_a_virtual_machine_is_never_recorded_as_physical`; tried here: `--machine physical` was recorded as virtual |
| Own memory on every system | `this_process_reads_itself_on_every_platform`, run by CI on the three systems |
| Licences of what is added | `test_the_kits_programs_link_nothing_the_workbench_does_not` |

### Seen on the way {#p4h-003-seen}

Sorite uses 1.5 % of one processor over ten idle seconds with a file open, and draws seven frames in that time. In a project of 5,000 files that was opened a few seconds ago it used 0.47 s of processor time within three idle seconds, after a second of rest. Both go to P4H-009.

The persistent CLI was not used for this package: its question was what happens on other systems, which the CLI cannot see from here.

### CI {#p4h-003-ci}

Run 52168270940 on `ab8ca648`, started by hand:

| Archive | Result |
|---|---|
| Linux x64 | Built; the kit ran from it and its file passed the review |
| Windows x64 | Built; every step up to the terminal ran. The terminal step then never ended: it typed commands of a Unix shell into `cmd`. Found here, corrected in P4H-004 |
| macOS (Apple Silicon) | GitHub gave it no machine: not verified |
| macOS (Intel) | Built; Rust and the WebView candidate passed on macOS as well |

The kit took the last five minutes of the hour the Windows build has. It is now a job of its own, after the build.

### Not verified {#p4h-003-limits}

- Every physical machine: FINAL-000.
- Conditions that need a real screen, such as the refresh rate and the scale on Windows and macOS.

## P4H-004: start and readiness {#p4h-004}

2026-12-27, on the VM of [P4H-001](#p4h-001-conditions).

- **Sorite is usable 14 ms sooner**: 124 to 110 ms warm, 216 to 197 ms after the system forgot every file. Each of 8 pairs agrees, and 40 further warm pairs.
- **A gap in the check before a rename is closed.** In a second C++ project of a running clangd, a rename could reach one of 46 files.
- **Lists of references say when they may lack some**, because the server is still loading.
- **An idle start opens no store and starts no program.** A test holds this.

### Where a warm start goes {#p4h-004-start}

| Part of 118 ms | Time | Whose |
|---|---|---|
| Until the window and its graphics context exist | 45 ms | the system and its driver |
| Reading the fonts of the machine, for the editor and again for its labels | 16 ms | Sorite, **now once, beside the window** |
| The session | 11 ms | Sorite; a third of it checked the bundled extensions, reading each text twice. **Now once, beside the window** |
| First toolbar, labels and painting | 46 ms | mostly the software renderer of a VM |

| Until usable, 15 pairs each | Median |
|---|---|
| Before | 123.2 ms |
| Each read once, one after the other | 114.9 ms |
| Session beside the window | 114.8 ms |
| Fonts beside the window | 113.4 ms |
| Both beside the window (kept) | 108.9 ms |

The two threads cost 0.4 MiB. A first measurement said 6 MiB: that was the program file itself, which the system counts differently after it was just written. Memory is therefore compared by the pages of the heap, or with both files written alike.

Opening a session and a folder in the core alone: 6.1 to 5.4 ms.

### Until a server's answers are complete {#p4h-004-ready}

One project of 300 small files for each language, first time, with the server's own signal. `sorite-perf --corpus DIR --trust --open FILE` prints it.

| Server | Folder opened until it runs | File opened until complete | The server's share |
|---|---|---|---|
| rust-analyzer | 72 ms | 2.6 s | over 99 % |
| clangd 22 | 70 ms | 7.9 s | over 99 % |
| typescript-language-server | 137 ms | 0.7 s | over 99 % |
| Pyright | 200 ms | 0.5 s | over 99 % |

All four in one folder: rust-analyzer 3.1 s and clangd 9.2 s after opening the folder. The servers share the processors; Sorite adds nothing. A folder with six languages lists its files and finds its projects in 10 ms, as one with Rust alone does, and holds 60 instead of 38 MiB.

### A second project in a running server {#p4h-004-second}

Asked directly, both servers answered a rename in the second project from one file. What matters is whether they say that they are loading before they answer.

| Server | Says it before the wrong answer |
|---|---|
| typescript-language-server | Always, also with 3,000 files. The check that exists catches it. |
| clangd, small database | Yes |
| clangd, 20,000 entries | **No**: it answers from 70 ms, and says so at 195 ms |
| clangd, 80,000 entries | **No**: from 280 ms, and says so at 850 ms |

A provider can now name the project of a file (contract 3.49). For clangd that is the nearest compile database. The first file of a further one makes the server count as loading until an index run that began or grew afterwards has ended. No time is waited and nothing is guessed from silence.

### Also corrected {#p4h-004-also}

- **Work on the interface thread.** For each build target, Sorite looked on the interface thread whether its package is a folder: two looks for each of 42 targets here. Each package is now looked at once, on a worker.
- **A member outside the folder.** `../../other` counted as below the opened folder, because only the text was compared. Sorite could read requirement files there.
- **`field-offset` 0.3.6** was withdrawn for a memory error on the day of this package. The two WebView programs use 0.3.8.
- **Windows, test of a bypassed containment** (run 52168270940): the program was stopped, but what it had started lived on, because the test gave it no job to end. `ide-process` does. The test now does too.
- **Linux, test of the page after a start** (run 52168254987): the test used a port again that could still answer for a moment, because a program that starts holds a copy of every open connection until it runs. 150 runs here did not fail. This cause is the likely one, not a shown one. The test now waits until the port is silent.

### Decisions {#p4h-004-decisions}

- **Nothing was put off.** Every part that is read is needed for the first picture; it is only read once, and while the window opens.
- **An unverified server stays silent in lists.** The status bar already says that Sorite cannot tell. A note in every list would be read as an error.
- **Servers that a manifest declares stay refused** for project-wide changes: nothing says when they are ready.

### Requirement to evidence {#p4h-004-trace}

| Requirement | Evidence |
|---|---|
| Breakdown, cold and warm | [Above](#p4h-004-start); larger workloads by the weekly comparison of P4H-002 |
| Nothing starts before it is needed | `idle_start.rs`: `a_start_without_a_folder_opens_no_store_and_starts_no_program`; `lazy_start.rs` |
| Fixes with before and after | Tables above |
| The same session as before | `startup.rs`: `a_session_prepared_ahead_is_the_same_session` |
| Readiness for each language, the server's share apart | [Above](#p4h-004-ready) |
| A second database and a second tsconfig | `refactoring_real.rs`: `clangd_second_database_first_rename_is_complete_or_refused` (without the change: "a partial plan: 1 files", in one of three runs), `typescript_second_project_first_rename_is_complete_or_refused`; `semantic_readiness.rs`: `a_further_project_opened_in_a_ready_server_is_awaited`; two unit tests of the tracker |
| References are marked while a server loads | `semantic_readiness.rs`: `a_server_that_reports_loading_as_progress_is_not_ready_before_its_load_ends` |

### Unified interface {#p4h-004-ui}

No view was added. The note of an incomplete list uses the line under a list of references that was there for projects that did not answer.

### Sorite through its own CLI {#p4h-004-cli}

Session 37 on this repository, seven calls. The question: what is said while rust-analyzer loads?

- *References* while it was loading: "No references found (incomplete: rust-analyzer is still loading …)". Agents had this note before; a person's list has it since this package.
- *Open for analysis* with `wait` came back after 45 s with "still loading", while the checks of this package used every processor. Asked again later, the three places that use the new function came in 0.8 s, all correct.
- The symbol index answered in 0.2 to 0.4 s and said itself that it was still being built.

### CI {#p4h-004-ci}

Extended run [52180625895](https://github.com/rowan-smith/sorite/actions/runs/52180625895) on `13499254`: every job for Linux and Windows passed, with the Windows measuring kit. On macOS the Rust tests, the preview host, the WebView development builds and the native one for Intel passed in the second attempt. **Not verified there:** the WebView candidate, which got no machine in two attempts, and the native development build for Apple processors with its measuring kit, which was still waiting on 2026-12-28.

### Not done, and where it goes {#p4h-004-limits}

- **Two large databases opened within a second of each other**: the index run of the first can be taken for that of the second. A database that a configuration of the *user* names is not seen: a rename is then refused although clangd is ready.
- **A database written anew while clangd runs** is loaded without a sign that Sorite waits for.
- **Opening a preview** (0.3 s here, up to 1.5 s on CI): not touched. It goes to P4H-008, which measures that host.
- **When recommendations are ready**: goes to P4H-009, with the other work in the background.
- **C# and Java**: their servers are not on this VM; no figure for them.
- Switching the folder takes 12 to 14 ms, of which the core has under 1 ms. The rest draws a window with new content, on a software renderer.
- The WebView build was not measured: it is frozen ([ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md)).

## P4H-005: large documents without JSON {#p4h-005}

2026-12-27. **Not built: the main window has no such transfer any more.** **Superseded by decision of the owner on 2026-12-28, not implemented** ([decisions](#p4h-008-owner)). The requirement lives on in the [design of the remote document transport](./remote-development-assessment.md#document-transport).

| Opening the 50 MB text file | Until it is shown |
|---|---|
| WebView workbench, Phase 2.5H ([H06](./phase-2-5h.md)) | 1.5 s; 77 MB went across the bridge as JSON |
| Native workbench at `13499254`, two runs | **0.16 and 0.17 s**; nothing goes across a bridge |

In the same runs, jumping to its end took 8 to 9 ms and the slowest typed character 9 ms. The WebView build was not measured again.

- **Why.** The native workbench and the core are one process ([ADR 0044](../adr/0044-native-workbench-and-editor.md)). The editor reads the core's own text.
- **What still goes between processes** is limited: a preview page to 2 MiB, a file read by the experimental workspace host to 4 MiB.
- **The WebView build** still has the transfer. It is the base of a later IDE in the browser ([ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md)), which will not use this desktop bridge but a connection to a remote service. A faster desktop bridge would be work on the part that is to be replaced. The recommendation is therefore to take the requirement (text in pieces, no JSON, what is visible first) into the design of that connection.
- **The 64 MiB limit** for a document stays. No measurement asks for a higher one.

## P4H-006: what fills the memory, and which allocator {#p4h-006}

2026-12-27, on the VM of [P4H-001](#p4h-001-conditions), Linux only. The owner has since approved jemalloc on Linux; [the integrated build](#p4h-006-integrated) was measured again on 2026-12-28.

### What is in use {#p4h-006-use}

Every allocation of the release build was recorded with `heaptrack`, and the program was stopped while idle. What was not given back by then is in use.

| Window | Heap in use | Of it |
|---|---|---|
| One small file, no folder | 41 MiB | **33 MiB belong to the software renderer** of this VM; about 6 to Sorite, 1 of them a picture of egui's logo |
| The Arrow repository, indexed and idle | 92 MiB | About 47 the renderer and the window; 17 the list of tests; 16 the page cache of the index; 3 the fonts and their pictures |

- **The goal of 150 MiB with a file open is missed here because of the renderer:** its heap, and most of the 52 MiB of libraries. What a machine with a graphics processor needs instead cannot be measured on this VM (FINAL-000).
- **The index's page cache** is a limit that was chosen with figures (ADR 0100). The engine offers no way to give it back while the store is open. P4H-011 owns it.

### Corrected {#p4h-006-fixed}

Found in the same recording:

- **The list of tests** kept each test inside the blocks of its map, and those were half empty. The map now points to the tests.
- **C++ and JavaScript tasks** compiled their search patterns again for each task that was resolved: 2,191 times when Arrow opens, a seventh of all allocations. Now once.
- **The window** had no picture of its own, so eframe showed egui's logo and kept 1 MiB for it. Now it has the system's own picture. Sorite has no icon yet.

They take 4 MiB off with Arrow open (224 to 220 MiB, three runs each, no overlap with the runs before). That is less than what is no longer in use, because the C library keeps the free blocks.

The parsing of a file **twice by the index** was suspected and is not there: the relation index asks for declarations only in generated files. The index and the editor do parse an open file separately (P4H-009).

### Allocators compared {#p4h-006-compared}

One build, six ways to start it: settings through `GLIBC_TUNABLES`, other allocators through `LD_PRELOAD`. Medians of four runs in turns, Arrow in a window three; `data/phase-4h-006-allocators.json`.

| | Before | Corrected | 4 arenas | mimalloc 2.1 | jemalloc 5.3 | jemalloc, gives back after 1 s |
|---|---|---|---|---|---|---|
| Start until usable | 106 ms | 104 | **121** | 100 | 103 | 103 |
| Small file, no folder | 141 MiB | 142 | 141 | 147 | 145 | 147 |
| Arrow in a window, idle | 224 MiB | 220 | 211 | 213 | 216 | **195** |
| Arrow without a window, idle | 125 MiB | 122 | 109 | 117 | 111 | **92** |
| 50 files open | 207 MiB | 206 | 202 | 208 | 175 | **172** |
| A 10 MB file, edited | 208 MiB | 208 | 197 | 203 | **164** | **164** |
| After 200,000 lines in the terminal | 203 MiB | 200 | 196 | **153** | 165 | 166 |
| The 200,000 lines themselves | 216 ms | 221 | 214 | 162 | 176 | 186 |
| Frame while typing, p95 | 2.8 ms | 2.7 | 2.8 | 2.7 | 2.7 | 2.7 |
| Page of a 900 KB file, p99 | 10.6 ms | 11.1 | 9.5 | 9.3 | 10.2 | 9.5 |
| Parsing again after a key, 900 KB | 4.9 ms | 5.2 | 5.2 | 6.6 | 7.2 | 7.6 |
| Processor time to index Arrow | 8.2 s | 8.2 | 8.4 | 7.9 | 7.9 | 7.9 |

- **One arena is rejected.** In a first round with nine variants (two runs) it cost 25 ms at the start, 4.0 instead of 2.6 ms a frame and **20 s instead of 8 s of processor time** to index Arrow: every thread waits for the same lock. Two arenas cost half as much again. The 52 MiB that EM-015 saw with one arena were real, and so is this price.
- **Four arenas** cost 17 ms at the start.
- **Fixed limits for giving back** (`trim_threshold`, `mmap_threshold`) cost 1 ms a frame and save little in the window.
- **jemalloc that gives back after a second** saves 25 to 44 MiB where a session has worked, and takes 5 more for one small file. Only the parsing in the background after a key in a 900 KB file is slower.
- **30 files opened and closed again and again** end at 185 MiB, with jemalloc at 161 (two runs).
- With jemalloc loaded, the core's unit tests and the suites for indexing, the text index and the tests view pass (411 tests).

### What adopting jemalloc would mean {#p4h-006-choice}

| Question | Answer |
|---|---|
| Unsafe code of our own | None: a crate declares the allocator. The register entries E-04 and E-05 stay unapproved |
| Licence | The crate `tikv-jemallocator`: MIT or Apache 2.0; jemalloc: BSD 2-clause |
| Maintenance | jemalloc's repository was archived in 2025; [Meta opened it again](https://engineering.fb.com/2026/03/02/data-infrastructure/investing-in-infrastructure-metas-renewed-commitment-to-jemalloc/) in March 2026 |
| Platforms | Linux. The crate's own list has no Windows with MSVC, and tests of jemalloc only on Linux x64. Windows and macOS keep their own allocator: nothing here says anything about them |
| Price | A C library in the build, and a thread of its own that gives memory back |

**Recommended:** on Linux only, with a decision record, after the owner agrees. Until then the C library's allocator stays, unset.

| Platform | Decision now |
|---|---|
| Linux | Keep the default; jemalloc proposed to the owner at the stop after P4H-008 |
| Windows, macOS | Keep the default. Not compared: this VM cannot, and a CI machine is too noisy for differences of this size |

### The integrated build {#p4h-006-integrated}

2026-12-28, after the owner's approval, on the same VM. The decision with licence, size, ownership and architectures is [ADR 0119](../adr/0119-jemalloc-on-linux.md). These figures replace those of the preloaded library: they are from three builds of one source, five runs each in turns (`data/phase-4h-006-jemalloc.json`).

| | System allocator | jemalloc, Rust only | jemalloc, all memory (chosen) |
|---|---|---|---|
| Start until usable | 94 ms | 96 | 94 |
| Small file, idle | 161 MiB | 165 | 161 |
| Folder open, idle | 202 MiB | 200 | **164** |
| 50 files open | 221 MiB | 193 | 192 |
| 30 files opened and closed again and again | 209 MiB | 211 | **177** |
| After 200,000 lines in the terminal | 217 MiB | 205 | **189** |
| The 200,000 lines themselves | 210 ms | 173 | 157 |
| A 10 MB file, edited | 224 MiB | 200 | 200 |
| A 900 KB file, scrolled | 238 MiB | 243 | **211** |
| **Large files, at the last key** | **292 MiB** | 415 | 384 |
| The same, highest | 341 MiB | 405 | 374 |
| Arrow without a window, idle | 131 MiB | 127 | **101** |
| Processor time to index Arrow | 8.1 s | 7.9 | 7.7 |
| Frame while typing, p95 | 2.6 ms | 2.5 | 2.5 |
| Page of a 900 KB file, p99 | 10.9 ms | 9.3 | 9.9 |
| Parsing again after a key, 900 KB, median and p95 | 3.8, 4.1 ms | 3.7, 4.1 | 4.0, 4.9 |

- **Large files:** the workload ends at the last key, before the second has passed after which memory goes back. In the soak test it is given back. The highest value is 33 MiB more.
- **Parsing in the background after a key** was 2.4 ms slower with the preloaded library. In the integrated build the median is 0.2 ms slower and the p95 0.8. P4H-009 looks for the cause.
- **What Sorite starts:** no variable is set, so nothing is handed on. The settings are read from the built program by a test.
- **Agent processes:** the 24 tests of containment also pass with `sorite` in the place of the small supervisor of the tests, so with jemalloc and its threads in the supervisor.

**Hours of use.** `tools/perf/soak.py` runs one real window for as long as asked: large files switched and edited, dozens of files opened and closed, searches, 100,000 terminal lines, another folder and back, a pause.

| Trial of three minutes, 14 rounds | System allocator | jemalloc |
|---|---|---|
| Memory after the first rounds, at the end | 431, **547 MiB** | 185, **186 MiB** |
| Highest | 674 MiB | 519 |
| Threads | 23 | 27 |
| Processor time | 107 s | 105, of it 0.35 for giving back |

**What the first long run found.** Two windows ran side by side, one with each allocator. With the system allocator the memory went up and down by a hundred MiB, and nothing could be seen in it. With jemalloc it rose in steps: 84 MiB of its own at the start, 93 after 80 rounds, 102 after 160, 119 after 320. Steps that double are a list that grows. A build that records who holds memory (jemalloc's own profile, 230 looks in 25 minutes) named two causes, both in Sorite and both older than this package:

| Cause | How it showed | Correction |
|---|---|---|
| **Letters drawn again.** The text library lets go of a font file that 128 layouts did not use, and gives it a new number when it is read again. Sorite's image of drawn letters went by that number, so every letter of that font was drawn into it once more | The image doubled until its limit: 16 MiB in the program and the same again as a texture. It would have been emptied then and filled up again | The image keeps the font files it has letters of. They are mapped, not copied, and all views share one mapping. `a_font_that_was_not_used_for_a_while_adds_no_glyphs_again`: without the correction 10 more letters in every round, with it none |
| **Processes that ended were kept.** Who waits for the end of a language server also asks how it ended, and so held the record of the process, which held it in turn | About 5 KiB with the last error lines for every start of a language server, for ever | Who is told is dropped with the thread that tells. `an_ended_process_lets_go_of_who_was_told` fails without it |

A third one is small and stays: egui remembers the place of every control that could take the keyboard and never forgets one that is gone. It had 448 KiB after 90 rounds. There is no way to empty it from outside.

**The run with both corrections.** Three hours, both allocators side by side, about 700 rounds each, neither with an error (`data/phase-4h-006-soak.json`).

| | System allocator | jemalloc |
|---|---|---|
| Memory in the first, the middle and the last 20 minutes | 539, 606, 552 MiB | 154, 157, **159 MiB** |
| Most it had between the rounds | 615 MiB | 162 |
| Highest during a round | 783 MiB | **508** |
| Threads, from beginning to end | 23 | 27 |
| Processor time | 5,284 s | 5,217, of it 20 for giving back |
| Times a thread waited or slept | 8.5 million | 8.6 |
| 100,000 terminal lines, first and best later 20 minutes | 130, 132 ms | 98, 103 |
| A character in a large file, the same | 8.1, 8.3 ms | 7.8, 8.4 |

- **Nothing grows in steps any more.** With jemalloc 5 MiB come in three hours, most of it in the first; egui's list of controls, above, is part of it. What the rest is was not looked for.
- **Times went up and down with the machine, not with the age of the window:** other work ran on it, and both windows slowed down in the same 20 minutes, the last ones too. After two hours and twenty minutes both were as fast as at the start.
- **The condition of long verification is met on this VM:** Linux x64, one session of three hours. Physical machines, other architectures and days of use are not covered.

### Not done, and where it goes {#p4h-006-limits}

- **The icon pack's 4.9 MiB** after leaving it: P4H-011, with the other caches.
- **Drivers of graphics cards** with jemalloc in the program: only Mesa's software renderer was used here. Physical machines, FINAL-000.

## P4H-007: many open files {#p4h-007}

2026-12-28, on the VM of [P4H-001](#p4h-001-conditions), Linux only, native workbench. The WebView's cache of four views, which gave the package its name, is frozen with that build ([ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md)).

- **1,000 open files take 261 MiB instead of 586**, and a typed character 9 ms instead of 18.
- **Up to 50 files nothing changes.**
- **No tab is ever closed and no document leaves the memory.** Only what can be made again from the text goes.

### Measured {#p4h-007-measured}

Files of five languages (Rust, TypeScript, Python, C++, Java), each hundredth a large one. The same folder and the same choices of tabs in every run; medians of three runs in turns. `data/phase-4h-007-open-tabs.json`.

| Open tabs | Memory at the end | Of it for the tabs | Open one more | Choose a tab | Back and forth between two | Typed character |
|---|---|---|---|---|---|---|
| 250 | 290 → **228 MiB** | 149 → 78 | 16 → 15 ms | 9.0 → 7.2 ms | 8.7 → 6.8 ms | 9.2 → 7.3 ms |
| 500 | 419 → **272 MiB** | 243 → 89 | 20 → 16 ms | 12.4 → 8.3 ms | 11.3 → 7.4 ms | 12.1 → 7.9 ms |
| 1,000 | 586 → **261 MiB** | 445 → 112 | 25 → 17 ms | 18.2 → 9.8 ms | 17.2 → 8.4 ms | 18.1 → 9.2 ms |

With 50 files a first round showed 6 MiB more, and four further runs in turns none: 214 and 213 MiB.

**The memory at the start differed by about 35 MiB between runs of the same build** (149 or 184 MiB), which is why 1,000 tabs seem to end below 500. The third column takes the start off each run and is the better figure: 0.45 MiB for each tab before, 0.11 now.

### What was wrong {#p4h-007-causes}

| Cause | Correction |
|---|---|
| The syntax worker kept the tree of every open file. A tree is many times the size of its text | Trees of files nobody works in are dropped, the longest unused first |
| The tab bar made the right-click menu and the path for the tooltip of **every tab in every picture**, also of tabs out of sight | The menu is made while it is open, the tooltip while the pointer is on the tab |
| The tab bar laid out and painted the tabs out of sight | They keep their place and their entry for screen readers, and are not painted |
| A colour list kept the room it had grown to | It is cut to its length |

### How a tree is dropped {#p4h-007-trees}

- **The limit is 256 KB of text** whose trees are kept, and always the four files used last, whatever their size. Past it, trees go until three quarters are left, so that one more file does not cost a tree each time.
- **The colours stay**, so a file that is chosen again is shown at once as it was. Its next edit or a new part in view makes the tree again, on the worker.
- **It does not follow the machine's free memory.** With 500 tabs, limits of 64, 256 and 1,024 KB ended at 255, 270 and 276 MiB with the same times (two runs). There is nothing to gain that would pay for asking three systems how much memory is free.

### Also corrected {#p4h-007-also}

A tab chosen elsewhere, for example in the list of open editors, could stay out of sight in a full tab bar. It is scrolled into view when the chosen tab changes; scrolling by hand is left alone.

### Requirement to evidence {#p4h-007-trace}

| Requirement | Evidence |
|---|---|
| Open tabs apart from what they hold | Tabs of a restored session were placeholders before ([lifecycle](../architecture/lifecycle.md)); now also the trees of opened ones |
| Used last goes last, hysteresis, made again when needed | `syntax_service.rs`: `trees_of_documents_left_alone_are_dropped_and_made_again` |
| Unsaved changes, undo, selections, scroll, folds, pins | Not touched: the text, its history and the view's place are never dropped. The desktop's tests for tabs, splits and recovery pass |
| Shared documents in splits | One tree for a document, whatever the number of views |
| Tabs out of sight stay usable | `shell_tests.rs`: `a_tab_out_of_sight_is_there_and_scrolls_into_view_when_chosen`, `a_focused_tab_opens_its_menu_from_the_keyboard` |
| 50 to 1,000 tabs, large files, several languages | Table above; workloads `open_files`, `tabs250`, `tabs500`, `tabs1000`. 10 tabs were not measured |
| Long conversations | One with 10,000 messages opens in 9 to 12 ms; memory from 195 to 199 MiB over the whole workload with 2,000 kept conversations (two runs) |
| The rise of 24 MiB since 2.5H | It is the WebView build's. For the native window, what fills the memory is in [P4H-006](#p4h-006-use) |

### Unified interface {#p4h-007-ui}

No view was added and the look of the tab bar is unchanged.

### Not done, and where it goes {#p4h-007-limits}

- **Language servers** keep every open file in their own memory. That is theirs, and goes to P4H-010.
- **What the core keeps for each open file** besides the tree is about 0.1 MiB here. It was not divided further.
- **Three lists that are made again for each picture** (test projects, dependency projects, run targets) were seen in the recording: P4H-011.
- **The agents' and skills' pages** were not measured on their own: P4H-011, with the other caches.
- Windows, macOS and a machine with a graphics processor: not measured.

## P4H-008: the browser engine of previews {#p4h-008}

2026-12-28, on the VM of [P4H-001](#p4h-001-conditions), WebKitGTK 2.52.6. The main window has no browser engine any more ([ADR 0044](../adr/0044-native-workbench-and-editor.md)), so this package looked at the one that is left: the host of a Markdown preview or an extension's panel.

- **Nothing in the engine is changed.** The one setting that helps was tried and rejected.
- **A preview that stays open costs nothing** once its scroll bar has faded.
- **Opening one takes 0.21 s here**, of which Sorite has 0.03 s and the engine the rest.

### Where the start goes {#p4h-008-start}

Medians of 40 starts of the release build, with a session bus. The times are from marks in a build made for this and not kept.

| Until | After | What happens |
|---|---|---|
| The greeting | 24 ms | Loading the program and its libraries; trying the sandbox |
| The engine's view exists | 102 ms | The connection to the display; 50 ms are the graphics library, which is loaded although the host draws without a graphics processor |
| The page is asked for | 177 ms | The engine starts the page's process in its sandbox |
| **The page is loaded** | **187 ms** | |
| Shown in the workbench | 213 ms | 99 openings in a window; the first took 231 ms |

The 0.3 s of P4H-004 were measured without a session bus: GTK then starts one itself. A desktop always has one.

### The setting that was rejected {#p4h-008-rejected}

`WEBKIT_DISABLE_DMABUF_RENDERER=1` keeps the graphics library out of the host.

| | Without | With |
|---|---|---|
| Page loaded, median of 40 starts | 187 ms | **137 ms** |
| Starts over 0.6 s | 0 of 40 | **5 of 40** |
| Memory of the host's own process | 83 MiB | 60 MiB |
| A page that animates a change of itself | works | **the host crashes** ([WebKit 324730](https://bugs.webkit.org/show_bug.cgi?id=324730), seen here with a panel) |

One start in eight that waits half a second longer is worse than 50 ms, and an extension's panel could end its own host. The mild form of the setting (`WEBKIT_DMABUF_RENDERER_FORCE_SHM`) does not crash and saves nothing. Turning compositing off by its variable took 654 ms.

### While a preview is open {#p4h-008-idle}

`tools/perf/preview_host.py`, the host and its engine's processes together:

| After the page was loaded | Processor time |
|---|---|
| Up to 2 s | 5 ms per second |
| 2 to 6 s | 40 ms per second: the scroll bar, which GTK shows and fades once |
| After 6 s | **0** (under half a millisecond per second) |

No caret blinks, because nothing in the page can be edited. The workbench adds one question every two seconds while a preview is shown, and ends a host that was hidden for a minute.

### Windows and macOS {#p4h-008-other}

From run [52180625895](https://github.com/rowan-smith/sorite/actions/runs/52180625895), on hosted virtual machines, 100 openings in the window each:

| | First | Later, median | Added memory while open | 30 s after closing |
|---|---|---|---|---|
| Windows, WebView2 | 7.2 s | 0.91 s | 110 to 121 MiB | at most 0.7 MiB more |
| macOS, WKWebView | 4.1 s | 1.5 s | 126 to 133 MiB | less than before |

What part of it is the engine's was not measured before. The *Preview host* job now runs `preview_host.py` on all three systems. Its first figures, from run [52199491353](https://github.com/rowan-smith/sorite/actions/runs/52199491353), 11 starts each after a first one, debug build of the host:

| Host alone | Greeting | Page loaded | Fastest to slowest | After 6 s idle |
|---|---|---|---|---|
| Linux | 35 ms | 266 ms | 255 to 286 ms | 0 |
| Windows | 10 ms | 442 ms | 352 to 977 ms | under 1 ms per second |
| macOS | 22 ms | 1,008 ms | 509 to 2,014 ms | under 1 ms per second |

- **All three rest when nothing happens.**
- On Windows and macOS nearly all of it is the engine: the host greets after 10 and 22 ms.
- **In the workbench it takes about half a second longer on both** (0.91 and 1.5 s). On Linux that share is 0.03 s. It was measured in other jobs, where each opening follows the end of the host before it and the window is drawn without a graphics processor. Which of these it is, was not found out; it goes to P4H-010, which owns processes that are started and ended.

### Also corrected {#p4h-008-also}

**A text search by an agent** read up to 32 MiB of files. Near that limit it passed over each file that did not fit in what was left, and said that these were "larger than 256 KiB". On this repository that were 717 files, of which most are small. It now stops at the limit and says so.

### Found by the extended run {#p4h-008-ci}

Run [52199491353](https://github.com/rowan-smith/sorite/actions/runs/52199491353) on `f1044fc4` failed two tests on Linux. Neither came from this package, and neither was run again until it passed.

**A wrong rename from the Java server: product.** Asked to rename the method `withVat`, JDT LS answered with a rename of the class `Prices` and moved its file. The same was seen once on Windows (run 50898607636) and left open.

- *Cause.* Reproduced here in 7 of 84 runs under load. The server's code looks for the method in what it knows of the file. Right after an edit it does not know the method there yet, and takes the class around it. That is from reading its compiled code, not from its authors.
- *Correction, for every language.* An answer that leaves the chosen name as it is never becomes a proposal. A notice says so and asks to try again. Before, the review would have shown the moved file, and it would have been up to the person to notice.
- *Evidence.* 48 of 48 runs with the real server; in two of them it answered wrongly, was refused, and answered rightly when asked again. `semantics.rs`: `references_formatting_rename_and_code_actions`; the unit test of `keeps_word`. clangd, rust-analyzer and typescript-language-server still rename in their real tests; the C# servers are not on this VM and are left to CI.

**"One open file" after leaving a project: the test.** All ten files open at the end belong to the one folder that is open. The count to compare with was taken before that folder had opened its own index, which a busy machine delays: 4 of 320 runs here. The test now waits for the index. 400 of 400 runs pass, and a leak made on purpose is still seen.

Extended run [52206475972](https://github.com/rowan-smith/sorite/actions/runs/52206475972) on `5eabdef2` had both corrections. Rust passed on Windows and macOS, and so did all real toolchains, the preview hosts on three systems and the native builds. One test failed on Linux. Two frozen WebView builds for macOS were cancelled and are **not verified**.

**"No wakeup although the debounce has not passed": the test.** A copy of unsaved text is due a set time after the *last copy*. The test counted from the *edit*. When a busy machine takes longer than that time to get from the copy to the edit, the edit is copied at once, and there is nothing left to wake up for.

- *Reproduced* with a pause of that length: the old assumption fails every time.
- *Correction.* The test counts from the copy, and both orders are tested: `the_last_edit_is_backed_up_without_another_event` and `an_edit_long_after_the_last_copy_is_backed_up_at_once`. Both still read the copy back and compare the text. 100 of 100 runs pass. Sorite itself is unchanged.

**After the owner's conditional acceptance** (2026-12-28):

- [52232030924](https://github.com/rowan-smith/Sorite/actions/runs/52232030924) on `f5d1bb11`, with the integrated allocator: Rust passed on Linux and Windows, and all real toolchains passed. Three macOS jobs, Rust among them, got no machine: **not verified**.
- [52240371933](https://github.com/rowan-smith/Sorite/actions/runs/52240371933) on `9693dede`: **Rust passed on macOS**, all real toolchains passed. On Linux and Windows the same two tests of the agent builds (AG-020) failed, because the runner's newer Cargo sorts its results differently ([record](./agentic-operation-validation.md#ag-020-reuse-ci)). The macOS jobs for the frozen WebView and the preview host got no machine: **not verified**.
- [52248575140](https://github.com/rowan-smith/Sorite/actions/runs/52248575140) on `6df00fca`: Rust passed on Linux and Windows, all real toolchains passed. One test failed in the frozen WebView on Linux and one in Rust on macOS; both are explained below. The macOS jobs for the frozen WebView and the preview host got no machine: **not verified**.
- [52265865150](https://github.com/rowan-smith/Sorite/actions/runs/52265865150) on `24a588e8`: both corrections hold, Rust passed on Linux and macOS, all real toolchains passed. Three tests failed in Rust on Windows and one check of the frozen WebView on Linux. **Two of the four are not explained** (below). The macOS jobs for the frozen WebView and the preview host got no machine: **not verified**.

- [52282896116](https://github.com/rowan-smith/Sorite/actions/runs/52282896116) on `432c3d10`: Rust passed on Linux and Windows, the frozen WebView passed on Linux, Windows and macOS, and all real toolchains passed. Neither of the two unexplained failures came back. The random test of icons and one window test on macOS failed; both are explained below. The macOS job for the preview host got no machine: **not verified** in this run. It passed in run [52271686814](https://github.com/rowan-smith/Sorite/actions/runs/52271686814) on `189c5588`.
- [52293761859](https://github.com/rowan-smith/Sorite/actions/runs/52293761859) on `8358da40`: Rust passed on Linux and Windows, the random test of icons passed, and so did everything else that ran. The macOS jobs for Rust and the preview host got no machine: **not verified**.
- **[52299599761](https://github.com/rowan-smith/Sorite/actions/runs/52299599761) on `ce8b4621`: everything that ran passed.** Rust, with its window tests, and the frozen WebView on Linux, Windows and macOS; the preview host on Windows; all real toolchains and the random tests. The macOS preview host got no machine in the first attempt and passed in the second, so every job of this run has passed.

**"No running language server" was not said: product, and the test.** The test asks for symbols while nothing runs and expects to be told so.

- *Cause.* Sorite asks its own symbol index first when that is ready. The note about the server was only given when the index was not. When the index came first and found nothing, the page was never told, so an empty list could mean that nobody who knows was asked. The test read the answer before the index had given it.
- *Reproduced* with the index ready first: the same line fails with the same message. In the core: `an_empty_answer_of_the_index_says_that_no_server_was_asked` fails without the correction.
- *Correction.* The note is given with the index's empty answer too. The test waits for the answer and checks the same sentence.

**"The agent was told" on macOS: the test.** Turning AI off tells an external agent through a thread of its own, so that Sorite never waits for an agent. The test looked at once. *Reproduced* with that thread 50 ms late: the same line fails. The test now waits until the agent was told, as the test beside it already did, and fails after ten seconds. Sorite itself is unchanged.

**Two tests on Windows: the tests.** One opened a folder in a way Windows refuses, the other compared a path in Windows' long form with the short one that Cargo gets. Both are new tests of AG-020. The first now opens folders as Windows wants it, so it checks the rule there too.

**"The program is up to date" on macOS: the test.** The window test of an agent's build made a folder in the project while it was built, to let the build script go on. Sorite says that such a program is *not known* to be up to date, and did. The test passed elsewhere only because the folder came before Sorite had compared the project: a run is shown as running a moment earlier. *Shown* here by printing both comparisons. The folder is now beside the project, and the same sentence is checked. Sorite itself is unchanged.

**An icon could end Sorite: product.** Extended run [52282896116](https://github.com/rowan-smith/Sorite/actions/runs/52282896116) on `432c3d10` ran out of stack while it tried random changes to pack icons.

- *Cause.* A path that is closed some thousands of times in a row (`zzzz…`). `svgtypes` 0.16.2, which reads paths for the renderer, calls itself once more for each close that changes nothing. Sorite's own check allowed up to 32,768 commands. An icon pack of an extension could therefore end the whole program, not only its own icon.
- *Reproduced* with the run's seed at the same place, and with that one icon alone.
- *Correction.* An icon that closes a path more than 64 times in a row is refused (`counts_are_bounded` in `ide-svg`, with 9,000 of them). The run's two million inputs pass with the same seed.

**The AI workbench opened in 57.8 ms on Windows, the limit is 50: unresolved.** The test measures the first use on the main thread in a debug build. Here it takes 0.6 ms. What it does is look for kept conversations, start one thread and wake two built-in extensions; it writes nothing. The same code passed in the four extended runs before. A busy machine would explain it and nothing shows it, so it is not called that. The limit stays, and the test now says which part took how long.

**The frozen WebView kept 166 MiB after 20 large files, the limit is 80: unresolved.**

- *What is known.* The same commit passed the same check in its other run with 28 MiB, and the 26 runs before lay between 24 less and 27 more. All 20 editor views were destroyed; 18 had been cleaned up by the engine, as in runs that passed.
- *Not reproduced.* 35 runs here with the same version of WebKit, nine of them with all processors busy: between 33 less and 26 more.
- *Likely, not shown:* the engine had not cleaned up in the 30 seconds that the check waits. Here it does so about a second after the last file closes, and not again.
- *What was done.* The limit and the time stay as they are. After its measurement the check now makes new objects until the engine has to clean up, and measures again. If it fails once more, that second figure tells whether something holds the closed files. Six runs with it: all 20 views gone, 2 to 21 MiB more.
- *It failed once more, and the second figure answers it* ([P4H-019](#p4h-019-webview)).

### Requirement to evidence {#p4h-008-trace}

| Requirement | Evidence |
|---|---|
| Each engine, idle and with figures | WebKitGTK [here](#p4h-008-idle), all three [on CI](#p4h-008-other) |
| Supported settings tried | [Above](#p4h-008-rejected). Nothing was adopted |
| Security settings unchanged | The host's code is unchanged |
| Accessibility, input, caret after a change | No change to test |
| No preview process kept warm | Unchanged ([ADR 0044](../adr/0044-native-workbench-and-editor.md) rule 5) |
| The search of agents | `agent_scans.rs`: `a_search_that_reaches_its_limit_stops_and_blames_no_file` |

### Unified interface {#p4h-008-ui}

No view was added or changed.

### Sorite through its own CLI {#p4h-008-cli}

Session 38 on this repository, five calls, 56 s of waiting, 2 KiB of answers. The question: who starts a preview host, and what ends it?

- The symbol index named the type in 0.1 s; two text searches named both places that start a host and the one that sets the hidden limit, in 0.3 s each.
- **The same searches showed the wrong count of large files**, which led to the correction above.
- *Open for analysis* with `wait` came back after 45 s with "still loading", and *References* was refused for the same reason. The text search had answered by then. This is the second session in a row; the time a large Rust project needs is P4H-010's.

### Not done, and where it goes {#p4h-008-limits}

- **The two WebView builds of Phase 3 039** were not measured again. That build is frozen ([ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md)); their earlier comparison stays the record.
- **Typing with the engine's caret**: only in the frozen build.
- **A machine with a graphics processor, and physical Windows and macOS machines**: not measured.

## Review stop after P4H-008 {#p4h-008-stop}

2026-12-28. The first block of the phase, P4H-001 to P4H-008, is done except for P4H-005, which is measured and proposed to be dropped. Work on P4H-009 waits for the owner.

### The block as a whole {#p4h-008-block}

The release build before the phase (`d2f7ee80`) against `f1044fc4`, on the VM of [P4H-001](#p4h-001-conditions), medians of five runs in turns; `data/phase-4h-008-block.json`. The last two rows are three runs.

| | Before | Now |
|---|---|---|
| Start until usable | 108 ms | **97 ms** |
| Open the large file of *scroll* | 45 ms | **38 ms** |
| Open the 10 MB file | 53 ms | **47 ms** |
| Open a folder in the core | 6.1 ms | **5.4 ms** |
| Frame while typing, p95 | 3.0 ms | 3.0 ms |
| Choose a tab, 50 open, p95 | 8.6 ms | 8.3 ms |
| 200,000 lines in the terminal, p95 | 177 ms | 188 ms, within the scatter |
| **One very long line: type a character, p95** | 13.8 ms | **14.2 ms, slower in 5 of 5** |
| **One very long line: go to its end, p95** | 12.6 ms | **13.4 ms, slower in 5 of 5** |
| Memory with 50 files | 223 MiB | 223 MiB |
| Memory, Arrow open and idle | 239 MiB | **223 MiB** |
| Memory, 1,000 tabs ([P4H-007](#p4h-007-measured), against P4H-006) | 586 MiB | **261 MiB** |

**The long line is half a millisecond slower and the cause is not known.** No package of this block changed how lines are laid out. It stays a workload of the weekly report and goes to P4H-016, which looks at drawing ([its answer](#p4h-016-longline)).

### Adopted and rejected {#p4h-008-choices}

| Adopted | Rejected, with figures |
|---|---|
| Settings read once and while the window opens (004) | One arena, four arenas, fixed limits for giving memory back (006) |
| Trees of files left alone are dropped (007) | A limit that follows the machine's free memory (007) |
| Tabs out of sight are not drawn (007) | `WEBKIT_DISABLE_DMABUF_RENDERER` for previews (008) |
| Tests and patterns kept once (006) | A binary transport in the frozen build (005, proposed) |

### Security and correctness {#p4h-008-security}

- No unsafe code, dependency, permission, network access or process was added.
- Corrected on the way: a rename that could miss files in a second C++ project (004), a wrong rename from the Java server (008), an agent's search that called small files too large (008).
- The exception for `RUSTSEC-2026-0724` stood then; it went with [P4H-013](#p4h-013).

### Decisions of the owner (2026-12-28) {#p4h-008-owner}

**The block.** P4H-001 to P4H-008 are accepted **on condition that the extended CI run of these changes passes**. A cancelled job stays unverified, and a failure is looked into before anything goes on. P4H-009 to P4H-014 follow after that, with priority for: syntax reused for exactly one revision, indexing in the background, memory of language servers, the time until a cold project has semantic answers, and the governance of resources. The two regressions with a very long line stay with P4H-016.

**jemalloc on Linux** is approved as the production allocator, subject to integration and long verification ([ADR 0119](../adr/0119-jemalloc-on-linux.md)). The saving that was measured with a preloaded library is not added to other results until the combined build is measured.

**P4H-005** is removed: superseded, not implemented. The checks and security requirements of the frozen WebView build stay, and the choice of frontend is not opened again.

**The dropping of syntax trees** ([P4H-007](#p4h-007)) is to be tested with several large documents that are switched and edited again and again, with the cost of building trees again and the churn of memory measured. It is part of P4H-009.

**The condition is met** (2026-12-28): extended run [52299599761](#p4h-008-ci) on `ce8b4621`. P4H-001 to P4H-004 and P4H-006 to P4H-008 are accepted; P4H-005 is superseded. What it does not cover:

- two failures of an earlier run that did not come back in the three runs since, and that nobody could explain: the memory of the frozen WebView on Linux, and the first opening of the AI workbench on Windows. They stay **unresolved**, with their limits as they were;
- the two regressions with a very long line, which stay with P4H-016.

### Asked of the owner {#p4h-008-asked}

1. Accept the block, and start P4H-009.
2. Drop P4H-005, and take its requirement into the connection for an IDE in the browser.
3. jemalloc as the allocator on Linux ([figures and price](#p4h-006-choice)), with a decision record.

## P4H-009: background work, indexing and search at scale {#p4h-009}

Done on 2026-12-28, after the first block was verified. What moved on: the comparison of native and provider answers and two agent runs at once to P4H-010, the rest of [change impact](#p4h-009-impact-quality) to Phase 4E. The text index stays off by default until the owner decides at the stop after P4H-014. Linux VM (4 CPUs), release builds; figures are advisory.

### A text is parsed once {#p4h-009-syntax}

The editor's syntax worker already has a tree of each open document. Two places parsed the same text again: a symbol search did so with every unsaved file **for each letter typed**, and the index did with every file that was saved.

- **Now both read the editor's tree** (`SyntaxTrees`). It is found by grammar and by comparing the whole text, never by a path or a number of a revision, so it cannot be the tree of another text. When there is none, because it was dropped (P4H-007) or is not ready, the text is parsed as before.
- **What an unsaved file declares is kept for its last revision**, so the next letter does not read the tree again. The unsaved text itself never goes into the index on disk.
- The session's main thread hands over a shared snapshot instead of a copy of each file.
- One quadratic step in reading declarations is gone.

| 900 KB Rust file with 27,000 declarations | Before | Now |
|---|---|---|
| One letter in the symbol search, until the answer (median, p95) | 225 and 249 ms | 2.7 and 46 ms |
| The main thread's part (median) | 0.62 ms | 0.20 ms |
| Processor time for six letters | 1.47 s | 0.07 s |
| Processor time to index the file once it is saved | 290 ms | 95 ms |

The 46 ms are the first letter after an edit, which reads the tree. Measured with `measure_lookups_with_a_large_unsaved_file` in `tests/symbol_index.rs`, three runs of each version. A first version of that measurement said that saving takes three seconds of processor time; that was the measurement itself waiting in a busy loop.

**The answers are the same.** `the_tree_of_an_open_document_declares_the_same` makes random edits in six languages and compares with a parse from the start wherever the text has no syntax error; before that rule 18,000 edits, broken text included, gave the same declarations. **Text with a syntax error is parsed anew**, see [below](#p4h-009-trees). So the figures above hold for text without one; the first letter after an edit that broke the text costs a parse, as before. `unsaved_buffers_and_file_changes_are_followed` checks that nothing of an older revision is answered.

### Threads of the index {#p4h-009-threads}

The index made new threads for every batch, even for one file. The coordinator now takes part itself, so one changed file starts none. Large batches still use up to six, and none stays when a batch ends.

### Dropped trees with several large files {#p4h-009-trees}

The owner asked for this test of [P4H-007's limit](#p4h-007-trees). `documents_that_lose_their_trees_answer_like_a_fresh_parse` works at random in seven files of four languages: edits, undo, looking at other places, closing and opening again, often before the worker has caught up. The limits are small there, so that trees go all the time. Each comparison takes colours, folds, the enclosing places and the whole tree against a parse from the start.

- **2,400 comparisons with 25,000 dropped trees: no difference** (twenty seeds, once). A shorter run is in the normal suite.
- **Text with a syntax error can differ, with or without dropping.** Tree-sitter goes on after an error in a way that can depend on the edits that led there. Without the service and with nothing dropped, 2,400 random edits each in badly broken text gave another tree 139 times in TypeScript, 8 times in Rust and in Python, never in C++, and never where the text had no error. For colours that is as it always was. The symbol index and the symbol search must not depend on it, so they now take the editor's tree only where the text has no error.

**What it costs**, files of 900 KB edited in turns, one key in each, 100 rounds, release build, `measure_large_documents_in_turns`:

| | New colours after a key, median and p95 | Memory at the end |
|---|---|---|
| Four files: no tree is dropped | 25, 69 ms | 240 MiB |
| Eight files, a tree is made again at each change of file | 169, 191 ms | **244 MiB**, the same after every 20 rounds |
| Eight files, nothing dropped | 28, 76 ms | 423 MiB |

The wait is on the worker: typing does not wait, and the old colours stay until the new ones are there. Only the first key in a file that was left for four other large ones pays it. **The limits stay.**

### Parsing in the background with jemalloc {#p4h-009-jemalloc}

[P4H-006](#p4h-006-integrated) had measured parsing after a key in a 900 KB file 0.2 to 0.8 ms slower with jemalloc. Repeated with `sorite-perf`, ten runs of each in turns:

| | System allocator | jemalloc |
|---|---|---|
| That workload, median of the medians and of the p95 | 5.3, 6.6 ms | 6.9, 8.5 ms |
| A flat file of the same size, one key every 0 to 1,500 ms | 46 to 60, 59 to 73 ms | **43 to 50, 49 to 87 ms** |

- **It is not the giving back of memory:** never giving any back changes nothing. Nor does one arena, no cache for each thread, a larger one, huge pages, none, or no thread of its own.
- The same build varies between 4 and 8 ms from one start to the next, with either allocator. That points to where in memory the tree happens to lie. **That is a guess**: this VM has no hardware counters to show it.
- It happens on the worker, never in a frame. **No setting is changed**, as the owner asked for no tuning without a demonstrated need.

### While nothing happens {#p4h-009-idle}

- **The core with 5,389 files open:** 0 to 0.02 s of processor time in five seconds, four runs. The 0.47 s that [P4H-003](#p4h-003-seen) had seen in three seconds did not come back; the likely reason is that the index still worked then. **Not reproduced, so not explained.**
- **The window with one file:** nothing at all in 24 of 28 seconds, by threads of the program. The rest are single pictures, drawn in software. The caret stops blinking some seconds after the last input. No loop and no polling was found, and nothing was changed.

### Searches of the whole solution {#p4h-009-searches}

Sorite gave every request ten seconds. The first search for the references of a widely used type needs longer, so it was cut off, and the person had to ask again. Now such a search has no deadline, and the same question asked again waits for the answer that is on its way.

Newtonsoft.Json, 951 C# files, the type `JsonConvert` with 2,290 references, first search after the start. "Before" asks again every ten seconds. Two or three runs of each, debug builds of Sorite, release builds of the servers:

| | Before | Now |
|---|---|---|
| Roslyn: until the list is there | 19.6 to 25.9 s, 2 or 3 searches | **14.4 to 15.7 s, one search** |
| Roslyn: processor time of the server | 57 and 75 s | **42 and 45 s** |
| csharp-ls: until the list is there | 16.9 to 18.9 s, 2 searches | 16.1 to 17.8 s, one search |
| csharp-ls: processor time of the server | 43 and 46 s | 42 and 43 s |

- **csharp-ls gains little time**, because it keeps what a cut-off search has read. What the person gains there is that nothing has to be asked twice.
- **Hovers while a search runs**, one every 100 ms after the last answer, one run each: median 7 ms and p95 145 ms with Roslyn, 66 and 876 ms with csharp-ls. The slowest took 6.7 and 1.6 s. They compete inside the server; Sorite holds none back.
- The figures of 2026-12-23 (28 to 59 s) were taken on a slower day of the VM, so compare within this table only.

| From the design (ADR 0108) | State |
|---|---|
| No deadline for searches; after 10 s a notification with **Cancel** | Built |
| The same question joins the search that runs | Built for references and implementations. An agent's search is refused while the person's own runs, and says so |
| At most two searches in one server, the rest wait | Built, in the queue that was there |
| An answer for older text is shown as such | Built for references: the list stays and says that places may have moved. Other searches are dropped by an edit, as before |
| A server that does not answer | Another request that runs into its deadline meanwhile says that the server is still searching. Sorite never restarts a server by itself. **No button for a restart** in that message; the command is where it was |
| Partial results | **Not built.** No server that Sorite knows declares them, so nothing could be tested |
| At most two background requests in one server | **Not built.** Nothing measured asks for it |

Tests: `searches_have_no_deadline_and_two_run_at_a_time`, `a_long_reference_search_is_kept_shown_and_can_be_cancelled`. The measurement is `tests/dotnet_baseline.rs`.

### Text search of agents {#p4h-009-agent-search}

`sorite.search_text` reads at most 32 MiB of files and then stops. In a larger folder the rest was out of reach, which [this repository showed](./phase-4-validation.md#persistent-cli) more than once.

- **It takes a `folder`**, with the same checks as the list of files.
- **Where it stopped is said**, with the hint to search the rest by folder.
- **With the text index on, files that cannot hold the text are not read.** It is the filter that the search window uses: a file counts as ruled out only if it is unchanged since it was indexed. What may be shared is decided before that, for each file, as before.
- No limit was raised. The text index is off by default, so without it only the folder helps.

`a_large_workspace_is_searched_by_folder_or_with_the_text_index` has 36 MiB of text and the word in the last file. It also changes a file after indexing.

### An index that never got done {#p4h-009-reindex}

The test of the agents' search turned the text index on in a folder of 36 MiB, and the index did not end. Two faults, both older than this package:

- **A folder with more text than one batch takes was begun anew each time.** It happened when an index was turned on, or had to be built again, while the folder was open, and a single folder held more than 32 MiB directly (1 to 16 MiB while the person types or the machine is busy). A processor stayed busy, and files further back were never indexed.
- **What was left when Sorite closed was never made up.** The stamps of the files still said that the index had read them.

Now the order to read a file again is kept in its stamp, so it survives a full batch, typing and a restart. `reindexing_a_folder_larger_than_a_batch_gets_to_the_end` and `a_reindex_that_a_shutdown_cuts_off_goes_on_in_the_next_session` failed before: 154,700 readings of 706 files without an end, and 41 of 300 files done. No search gave a wrong answer through it: the text search reads every file that the index does not cover. The symbol search could lack names.

### The file watcher {#p4h-009-watcher}

| | Before | Now |
|---|---|---|
| **A file that is written without a pause**, such as a log | Every event put the batch off again: no other change was seen as long as it went on | A batch waits one second at most, up to four while it goes on |
| 5,000 files change at once while 5,000 are open: longest turn of the main thread | 1,710 ms | **18 ms** |
| 202 folders that are polled, 5,000 files open: longest turn | 67 ms, every five seconds | 9 ms |
| 512 new folders, as **Agents & Skills** can bring | One turn of 18 ms | 64 folders in a turn |

Two of these were one mistake: each changed path, and each polled folder, was compared with every open document. Tests: `a_file_that_is_written_all_the_time_holds_no_change_up` (failed before), `many_folders_are_watched_a_few_in_each_turn`; measurement `measure_a_large_batch_with_many_files_open`, release build, two runs.

- **The budgets stay** at 2,048 watched and 256 polled folders. Nothing measured asks for others.
- **Watching whole trees was considered and left out.** Windows and macOS offer it, but it reports every file that a build writes into ignored folders, and Linux would still need a watch for each folder. What it would bring is that the index hears of changes in folders nobody has opened. Today a rescan finds those. **Not measured**: this VM has only Linux.

### The text index {#p4h-009-text-index}

It is off by default. With it on, a search was **slower** than one that reads every file, because for each file that it ruled out it unpacked thousands of stored trigrams to look at one number. Building it spent most of its time in small sets of numbers.

| Release build, 4 CPUs | Files, text | Build, before and now | Search for a word that is nowhere: without the index, before, now | File on disk after the first session, after the next |
|---|---|---|---|---|
| cpp-medium | 1,715, 22 MiB | 5.5, **3.6 s** | 100, 89, **19 ms** | 26, 26 MiB |
| Sorite | 2,321, 37 MiB | 30.1, **9.9 s** | 158, 204, **36 ms** | 78, **41 MiB** |
| polyglot-monorepo | 5,408, 64 MiB | 50.4, **15.0 s** | 325, 384, **79 ms** | 104, 104 MiB |

- The build time includes the symbol index. What is left is mostly parsing for that.
- **Free pages are given back** when a store is opened and they are more than half of what is used. It takes 0.3 s for the 78 MiB, once, before anyone reads. The third project's file stays below that. Test: `a_store_full_of_free_pages_shrinks_when_it_is_opened` (failed without it).
- The figures above were taken with all files in the memory of the system. A first search after a start of the computer gains more; **that was not measured**.
- **The setting stayed off** until the owner approved it on 2026-12-31 ([below](#p4h-009-default)). For it speaks a search four to five times as fast, against it 1.1 to 1.6 times the size of the source on disk.

### On by default {#p4h-009-default}

**Approved by the owner on 2026-12-31**, with an opt-out for everywhere and for one workspace, and these requirements:

| # | Required | Done |
|---|---|---|
| 1 | Trust, exclusions, the protection of files with secrets and the limits of what AI may see stay as they are | Unchanged code: the index reads what search reads, starts no program, and never takes in a file made to hold secrets. AI tools search as before, without it |
| 2 | A stale, incomplete, missing or damaged index never changes what a search finds | Unchanged, and tested against a full search (`random_files_and_queries_give_the_scan_s_results`). New: listings of folders are not used while indexing is held back |
| 3 | The person's work comes first; the start is not later; background work is bounded and can be stopped | Table below. Limits: 4 workers, 2 GiB for the store |
| 4 | The size is shown, and space can be given back on request | Settings, *Performance*: size of the text index, of the other indexes, unused, and of other workspaces, with two buttons ([picture](/img/docs/guides/settings/index-space-dark.png)). `unused_space_is_given_back_on_request` |
| 5 | Off stops the work and removes the text index, and leaves the other indexes | Everywhere or for one workspace; the file shrinks at once. `it_is_on_by_default_and_off_for_one_workspace_removes_only_it`, `an_index_turned_off_elsewhere_goes_when_its_workspace_opens_or_on_request` |
| 6 | A full disk or a failed write harms neither editing nor search | Below 1 GiB of free space indexing waits. A write that finds no room removes the text index, tells the person, and the rest goes on. Tested on a real file system that was filled during indexing, four of four runs (`a_file_system_that_fills_up_impairs_nothing`), and in every run with a simulated one |
| 7 | Versions of the format, and a safe new build after damage or an incompatible change | Unchanged ([P4H-014](#p4h-014)): a damaged or newer store is put aside and built again |
| 8 | P4H-017 measures it: built cold, searched warm, processor time, size, and the editor meanwhile | First figures below, the whole in P4H-017 |

First figures, `polyglot-monorepo` (5,408 files, 64 MiB), release build without link-time optimisation, Linux VM with 4 cores, runs in turns, no window:

| | Text index off | On |
|---|---|---|
| Opening the folder | 9 to 10 ms (the first run of the process, 812 ms, left out) | 9 ms |
| All indexes built after | 3.6 to 5.6 s | 14.2 s |
| Processor time for it | 8.1 to 8.4 s | 17.2 to 17.5 s |
| On disk | 21 MiB | 104 MiB |
| Longest turn of the main thread meanwhile | 0.3 to 1.1 ms | 0.2 ms |
| A letter typed while there is work to index, longest | 0.06 ms | 0.07 ms (indexing waits) |
| Search, four texts | 316 to 319 ms | 66 to 121 ms |

In Sorite's own source (2,321 files, 36.5 MiB) a search takes 32 to 73 ms instead of 152 to 158. The file has 78 MiB after the first build, of which 37 are unused, and 41 MiB from the next session on.

What came up:

- **Every project with a text file over 2 MiB showed "Index incomplete".** Search reads such a file itself, so nothing is missing. The note now comes only when a symbol or a relation could be missing.
- **An old `false` was no choice.** Sorite wrote the default of that time into the settings. Such a value counts as the default; one written by hand or chosen since counts as chosen.
- **After a write error the store takes nothing more** until it is opened again. The indexer went on reading files for nothing. It now stops, and the store is opened again.
- **The measurement of 2026-12-28 compared with a session without the index by its default.** It now turns it off by itself.

Not done: the free space of the disk is not read on Windows, which needs a system call without an approved exception; there the failed write is what stops indexing.

CI, `3ce46042`: extended run [52933477996](https://github.com/rowan-smith/Sorite/actions/runs/52933477996). Every test passed on Windows and macOS, the first time this ran there. On Linux every test of the suite passed too, but **the job failed**: the disk was full while the window of the WSL experiment was being built, so its two checks did not run. The job now makes room before that step; not verified until the next extended run. Push run [52933456092](https://github.com/rowan-smith/Sorite/actions/runs/52933456092) passed.

Two advisories came out while this was checked, RUSTSEC-2026-0740 (`zbus`) and RUSTSEC-2026-0741 (`zvariant`): one message on D-Bus can end the connection or use up memory. Both are fixed by a patch release, which every program Sorite builds now has (`zbus` 5.19.2, `zvariant` 5.15.2). No exception was needed.

Session 48 through the command line client asked who else decides by file ending whether an index takes a file. The text search answered in 0.3 s; the language server was still loading after two waits of 45 s, so both questions about references were refused and plain search answered them. 6 calls, 2 refused, 106 s of waiting. Seen on the way: the search tool for agents spends its limit of 32 MiB on pictures too, and does not use the text index.

### Symbol search in very large projects {#p4h-009-symbols}

- **The best match could be missing.** A search kept the first 20,000 matches it met and sorted those. In a larger project the exact name could come after them. Now only the worst are dropped (`the_best_match_is_found_behind_thousands_of_others`).
- 500,000 declarations, one letter typed: 97 to 151 ms, before 157 to 160 ms, on a worker that stops when the next letter comes. An index by name would help here, but the package excludes new kinds of index, and 500,000 declarations are more than any project measured so far (83,000).

### Memory, battery and heat on Windows and macOS {#p4h-009-signals}

The indexer slows down when memory runs short or a laptop runs on battery. It knows that on Linux only, from files. Windows and macOS tell it through system calls (`GlobalMemoryStatusEx`, `GetSystemPowerStatus`, `host_statistics64`, IOKit), and Sorite has no approved `unsafe` code for them ([ADR 0064](../adr/0064-unsafe-rust-exception-policy.md)). Starting a system program to ask would cost more than it saves. **Not built, and nothing is guessed**: the reading is shown as unknown. An exception would need the owner's approval.

### The project model in a very large solution {#p4h-009-projects}

3,000 .NET projects, each with one reference, release build. A project file is saved (`measure_the_owner_thread_in_a_very_large_workspace`), three runs in turns, medians in brackets:

| Sorite's main thread | Before | After |
|---|---|---|
| Asking for the projects again | 61 to 118 ms (65) | under 1 ms |
| Taking the answer when it says the same | 181 to 329 ms (214) | 46 to 77 ms (51) |
| Taking the first answer | 109 to 148 ms (124) | 96 to 113 ms (100) |

- **The model was built three times for each change**, twice of them from the old report. A model that is only labelled "stale" now shares its contents, and a report that says the same keeps it.
- Tasks were matched each with every other, and so were the tasks of a project with all tasks. Test and package lists copied every project. All are now looked up once.
- **A fault:** when a project file changed again before the search was over, the model was empty until the next answer. The report from before both changes now stays (`the_model_stays_while_projects_are_found_again`).
- **A bound that was missing:** projects that all list one shared folder made an edge for each pair, 8 million for 4,096 projects, before the list was cut, and the references between projects could be what was cut. Shared folders now stop at the bound of 65,536 and references come first (`a_folder_shared_by_all_projects_stays_within_the_bound`).
- **Evaluated models are not kept across restarts.** One is made only when the person asks, takes 0.5 to 2 s, and would need a proof that no imported file and no tool changed since. After a restart the static facts show, and evaluating again is one command.

### The limit on files {#p4h-009-file-limit}

A folder may have 500,000 files in the index. Each reading counted, so a file that changed often counted often. At the limit, changed files that the index already held were no longer updated. Now a file counts once, also across sessions, and a held file is always read again. `a_file_that_changes_often_counts_once_towards_the_limit` fails on the old code.

### Memory after a folder is closed {#p4h-009-memory}

5,384 files (`polyglot-monorepo`) opened, indexed from nothing with both indexes, and closed, six times in one process (`measure_memory_after_indexing_and_closing`, without a window). PSS after closing: **49 to 50 MiB with jemalloc**, 93 to 98 MiB with the system's allocator. Neither grows. Threads and open files are the same after each round.

### A language server that starts beside the index {#p4h-009-server-start}

Sorite's own source, 4 processors, rust-analyzer until it says it is ready, six runs each with the index built from nothing:

| | Server ready | Index built |
|---|---|---|
| No index | 12.1 to 12.7 s | |
| Index as it is | 14.3 to 14.9 s | 11.1 to 11.4 s |
| Index with one worker while a server loads | 14.3 to 15.2 s | 13.5 to 14.7 s |

**Not adopted:** the index took a quarter longer and the server was no sooner ready. What contention costs in a build with fewer processors was not measured. Whether the index should give way to a search or to a terminal was not measured either.

### Change impact, architecture and recommendations {#p4h-009-impact}

What was left of them on Sorite's main thread, read in the code and then measured with the 3,000 projects above:

- **The architecture graph looked for each project's manifest on disk**, up to nine files a project, although its description said that it reads none. A manifest is now looked for when it is opened or when a broken rule names it. The graph: 22 to 23 ms before, 32 to 73 ms the first times; **2 to 3 ms now**.
- **Change impact followed the dependents of every project** and went through all references at each step, up to 512 steps for each of the 3,000. It now follows only the projects that changed, on its worker (`dependents_are_followed_within_a_bound`). What the old way cost was not measured.
- **For a refactoring preview, each file's text planned the whole refactoring again**, and that reads every closed file: 300 files, 90,000 readings. All texts now come from one plan. That one plan still runs on the main thread, as for the preview itself.
- With more than 300 changed files, every further one was still looked up on disk. Now it is not.
- **Recommended extensions** are ready 13 to 136 ms after a folder opens and 9 to 71 ms after a project file changed (`polyglot-monorepo`, `dotnet-medium`, Sorite; three runs each). One reading at a time, one more when something changed meanwhile, at most 64 projects, and nothing polls. Project facts are not stored between sessions, so there is no start with stored ones to compare.

### How good the answers of change impact are {#p4h-009-impact-quality}

Change impact finds users by name, and most of what it found was chance. It now says which files have more than the name to show, and lists them first:

- the file also imports the module that declares the name, or writes `module::name`, or
- at most ten files have the name, and the declaration is not private to its own file.

The other files follow under a title of their own. **Nothing is left out**, and each row says its basis.

Measured with the harness of [P4-030](./phase-4-validation.md#p4-030-measurements): one changed file of a commit is given, and the other files of that commit are to be found.

| Corpus | Commits | All files found: precision, recall | Likely files alone: precision, recall |
|---|---|---|---|
| Flask (Python) | 86 | 9.7 %, 49.0 % | **36.8 %**, 34.4 % |
| axum (Rust) | 35 | 7.4 %, 54.3 % | **21.8 %**, 36.0 % |
| Sorite (nearly all Rust) | 60 | 2.1 %, 19.2 % | **9.2 %**, 8.3 % |

About four times as many of the files listed first were right. They hold two thirds of the right files in Flask and axum and under half in Sorite. **How far to trust this:**

- The rules were chosen while looking at these three histories, so they fit them better than others. Of Flask, 26 of the 86 commits were not looked at before.
- A file changed in the same commit is a stand-in for a file that broke, as in P4-030.
- One in ten in Sorite is still poor. **It stays an experiment and off by default.**

Not done, and carried to [the architecture package of Phase 4E](https://github.com/rowan-smith/Sorite/blob/main/next-impl/phase-4e/002-architecture.md): references confirmed by a compiler or a language server in place of names, with aliases, re-exports, overloads and frameworks; test cases reviewed by somebody else; and figures for C#, Java, TypeScript and C++, whose test projects here have no history.

### Typing and scrolling while the index is built {#p4h-009-window}

The native window, drawn in software, with a folder of 5,400 files opened for the first time. Three runs each, medians of the runs:

| | Both indexes off | Both being built |
|---|---|---|
| One key in a 900 KB file shown twice, median and p95 | 20.0, 21.7 ms | 20.4, 22.3 ms |
| 40 lines down, median and p95 | 19.0, 20.4 ms | 20.5, 25.8 ms |

Typing stops the index, so it costs nothing. Going through a file does not stop it, and the slowest frames take 4 to 6 ms longer until the index is done. **That stays:** an index that waits for each movement would not get done while somebody reads, and it is built once.

### Git in a large repository {#p4h-009-git}

20,000 files, 8,000 of them changed or new (`measure_a_large_repository`, two runs). Reading the status takes 0.1 to 0.4 s on a worker. The longest turn of the main thread is 10 to 18 ms with 8,000 changes and under 0.3 ms with one. At most 10,000 changes are kept for a repository, and the view says when there are more. Nothing was changed.

### CI {#p4h-009-ci}

- `6b342cde`, extended run [52368899092](https://github.com/rowan-smith/Sorite/actions/runs/52368899092): Linux passed. **One test failed on Windows**, `an_open_page_costs_no_work_and_opening_again_leaves_nothing`: "19 after 16". A fault of the test: it took the difference of two numbers that count the readings of the whole process, tests beside it included (they began anywhere from 8 to 25 in 25 local runs). It now counts its own page's readings; the limit is the same. macOS had no machine: **not verified**.
- `d81527dd`, extended run [52380225844](https://github.com/rowan-smith/Sorite/actions/runs/52380225844): Linux and Windows passed. The Rust tests on macOS were cancelled for want of a machine: **not verified**.

- `647a9486`, extended run [52391956037](https://github.com/rowan-smith/Sorite/actions/runs/52391956037): Linux and Windows passed, the failed test of `6b342cde` with them. The three macOS jobs were cancelled for want of a machine: **not verified**.

### With Sorite itself {#p4h-009-cli}

Session 39 through the persistent CLI asked where source text is parsed: 8 calls, none refused, 1.5 s of waiting, 4 KiB of answers. The definitions and their callers led to the two places above.

## P4H-010: language servers, builds and agents under control {#p4h-010}

Done on 2026-12-28. Development VM as in [P4H-001](#p4h-001-conditions), rust-analyzer 1.97.0. Provider contract 3.57.

### A slow start and a server that hangs {#p4h-010-start}

A server had 60 s to initialise, whatever the machine did meanwhile. csharp-ls missed that on Windows beside other builds in 4 of 7 runs. It now may go on **while it is at work**, up to 300 s: its process tree uses processor time, or it writes something. The status bar says "still starting". A server that does nothing is still given up after 60 s, plus one look of at most 15 s.

Evidence: `start_watch.rs`, `a_slow_server_at_work_may_go_on_starting_until_the_last_limit`, `editing_goes_on_while_a_server_starts` (typing, undo and saving while the server has not answered; it then gets the text as it is by now).

**Not verified:** the csharp-ls case itself on a Windows machine under load.

### Builds beside a server that starts {#p4h-010-builds}

`measure_a_server_that_starts_beside_builds`: Sorite's own source, rust-analyzer, release build, ripgrep built again and again beside it. Two runs each; the first of all, with cold build scripts, is left out.

| Beside it | Ready | First completion | Longest hold of Sorite's thread |
|---|---|---|---|
| Nothing | 13.1, 13.5 s | 0.6, 1.1 s | 9, 17 ms |
| One build | 54.3, 25.9 s | 2.9, 1.5 s | 54, 36 ms |
| Four builds | 57.7, 57.7 s | 3.6, 2.9 s | 48, 70 ms |
| **One build that gives way** | **19.6, 18.9 s** | 0.6, 0.9 s | 13, 24 ms |
| **Four builds that give way** | **24.3, 24.7 s** | 1.3, 1.4 s | 21, 24 ms |

So builds, checks, restores and test runs now [give way](../architecture/process-supervision.md#gives-way) with everything they start. In this measurement the builds got the lower priority from `nice`; that Sorite sets the same is checked by `a_tree_that_gives_way_does_so_with_its_descendants` on every system. How much longer such a build takes was not measured: beside four, one round was started in the 24 s that the server needed, where it had been three in 58 s. Alone, a build has all processors as before.

**What held the thread** was looked at with every step of a turn timed. Most of it is the system taking the processor away for 4 ms at a time, in any step. One part was Sorite's own: until the machine's tools were looked for, the check for missing tools looked for them again for each project and threw the answer away (10 to 38 ms with 23 projects, more with more). It now waits (`projects_are_not_judged_while_the_tools_are_looked_for`).

**Not measured:** Windows, macOS, and other servers.

### rust-analyzer's memory {#p4h-010-rust}

Sorite's own source, 474,000 lines, one setting changed at a time, two runs each. Memory is that of the process.

| | Ready | Memory when ready | Processor time | First Find References | Memory after it |
|---|---|---|---|---|---|
| As it is | 10 to 14 s | 4.1 to 4.3 GiB | 26 to 28 s | 2.5 to 2.7 s | the same |
| **`cachePriming` off** | 1.8 s | **2.1 GiB** | 10 s | **13.2 to 13.5 s** | 4.2 GiB |
| `cachePriming` with one thread | 19.5 to 20 s | the same | the same | the same | the same |
| `lru.capacity` 32, no check on save, two threads | 10 to 15 s | 4.1 to 4.4 GiB | 26 to 34 s | 2.5 to 2.9 s | the same |

All gave the same 240 references and 7 symbols. Completion and Go to Definition took 25 to 60 ms in all.

Only one setting matters, and what it saves is gone after the first search through the project. It is an experiment, **off by default**: `experiments.servers_load_less`, "Language servers load less ahead" (`loading_less_ahead_restarts_the_server_and_can_be_taken_back`). Whether it should be the default is for the owner to decide after P4H-014.

### Short memory {#p4h-010-memory}

A server whose files are all hidden [gives way](../architecture/lazy-loading.md) when the system says that programs wait for memory (`a_server_of_hidden_files_gives_way_to_short_memory_and_comes_back`). Linux only, for want of a reading elsewhere. The test pretends the shortage; a machine that really ran short was not tried.

### What each agent uses {#p4h-010-agents}

The Agents window shows memory, processes and processor time of the programs that an agent's session started, with everything below them, also after they ended. Nothing new is sampled: the figures are those that hold the session to its limits.

**A defect found on the way.** An agent's test runs, builds, listings and conversions of profiles each had a pool of their own. They did not follow `[ai.agent.limits]` but the built-in limits, did not share them with the session's debugging, and left no record for a restart after a crash. ADR 0102 asks for one pool. Now there is one (`two_agents_test_in_turn_and_each_is_counted_for_itself`, which fails without the fix).

Two agents cannot test at the same time: the second is refused until the first is done. So there is no sum of two test runs to measure.

### Processes left behind {#p4h-010-orphans}

[What happens to each kind of program when Sorite is killed](../architecture/process-supervision.md#sorite-killed). rust-analyzer, Pyright and the TypeScript server were started as Sorite starts them and their parent was killed: all processes had ended after 1.5 to 1.9 s, with and without the parent's id in the handshake. Closing, withdrawn trust and a crashed supervisor were covered before (`agent_cleanup.rs`, `tasks.rs`, `contained.rs`).

### Limits on tasks and debug sessions {#p4h-010-limits}

Four tasks and four debug sessions at once **stay**. Four builds that give way no longer starve a server, and no workload here wanted more.

### Not done, and where it goes {#p4h-010-open}

- To [P4H-011](#p4h-011): clean-up of embedded regions, and what the resource monitor, profiling and extension recommendations cost.
- To [P4H-017](#p4h-017-carried): native and provider answers on matched questions, further servers one setting at a time, modes such as Economy, and the references of other target frameworks that csharp-ls misses on Windows.

### With Sorite itself {#p4h-010-cli}

Session 41 through the persistent CLI asked who starts programs for an agent: 5 calls, one refused, 90 s of waiting, 3 KiB of answers. *References* listed four places where two were known, and one of them, the conversion of profiles, still had its own pool. What failed: the first 80 s went to waiting for rust-analyzer in a copy that had never been built.

### Checks on the three systems {#p4h-010-ci}

Every local check passed on `7ac03751`, after two stored descriptions of the Agents window got its new line about programs. Extended run [52415963596](https://github.com/rowan-smith/Sorite/actions/runs/52415963596) on it: Linux passed, with every real tool; on macOS the WebView job passed and two jobs got no machine (not verified); the Windows job **failed** with the two tests below. The push run [52415151545](https://github.com/rowan-smith/Sorite/actions/runs/52415151545) failed with the third.

| Test | Cause | Correction |
|---|---|---|
| `a_server_of_hidden_files_gives_way_to_short_memory_and_comes_back`, Windows | The test named a file by the temporary folder's second name, which is a short one there, so the file on screen counted as hidden. The window uses the core's names. Repeated on Linux with a linked folder: same line | The test names files as the core does |
| `when_sorite_is_killed_its_language_server_ends`, Windows | The stand-in for Sorite waited for background work, and that ends at once when there is none. It was gone before the slower process list of Windows was asked | It waits by the clock |
| `a_download_says_what_came_and_a_stopped_one_is_uncertain`, Linux | The test removed the mark of the first download after it had started the second, and sometimes removed the second one's | It removes the mark first |

All three are faults of the tests. No limit and no check was changed. The push run of `19936a58` and the second attempt on `647a9486` show red only because macOS jobs were cancelled before a machine was found: not verified.

## P4H-011: what Sorite keeps {#p4h-011}

Done on 2026-12-29. Development VM as in [P4H-001](#p4h-001-conditions).

Every list and map that lives as long as the window was read through, 466 of them. [The table](../performance.md#kept) names those with content, their limits and when they go. Nearly all had a limit already.

### Corrected {#p4h-011-fixed}

| What | Before | Now |
|---|---|---|
| **Undo after 10,000 steps** | The oldest steps go. Undone as far as possible, a file that was never saved then **counted as saved**, so it could be closed without a question | The state before the oldest step has a number of its own |
| Undo of large changes | No limit on size | 64 MiB for a file; the newest step always stays |
| What an outside agent read | Kept until Sorite closed, for each run | Goes when its run ends |
| Toolbar, with each picture | Copied all problems and test results of up to 20 runs, and every run target, sorted | Asks for the runs that have not ended; targets are kept until tasks change |
| Tests and Dependencies views, with each picture | Every test counted, both lists copied, to know whether they are empty | Asks only that |
| Downloads of removed tools | Stayed for good | Go after 30 days |
| Indexes of folders nobody opens | Stayed for good, 22 MiB for 5,384 files | Go after 60 days |

`undo_is_bounded_and_forgotten_edits_are_not_clean` fails without the first correction. What the pictures save was not timed. A setting of the indexing budget that named a cache size and changed nothing is gone.

### The index's pages {#p4h-011-index}

The engine keeps pages in memory for as long as a folder is open. Release build, two runs for each size, system allocator:

| | 16 MiB | 4 MiB | 1 MiB |
|---|---|---|---|
| Build the index, 5,384 files | 3.6 to 3.8 s | 3.7 s | 3.6 to 3.8 s |
| Look up a name, median of ten | 18 to 19 ms | 23 ms | 23 ms |
| Memory after 200 lookups | 53 to 62 MiB | **42 to 45 MiB** | 44 MiB |

With the text index on Sorite's own source (78 MiB of index) a build took 9.4 to 9.6 s with 16 MiB and 9.6 to 10.6 s with 4, and a search 33 to 71 ms and 35 to 74 ms.

**Now 4 MiB.** A lookup takes 4 to 5 ms longer, on a worker, and the memory is saved the whole time. The system keeps the file's pages as well, and gives those back when memory is short. Opening the store again after a quiet time was not tried: another window could take it meanwhile.

### Measured and left {#p4h-011-measured}

- **An icon pack that was left** kept 4.9 MiB. With jemalloc all of it is back after three seconds: 53 MiB before the pack, 57 with it, 43 after (three runs).
- **Conversations**: 10,000 kept messages left about 13 MiB behind when AI was turned off. Now 4 (two runs).
- **The resource monitor** with 106 processes takes 0.45 % of a processor and 0.6 MiB while it is shown, nothing while hidden. One look takes 4.5 ms, on its own thread.
- **Files** opened and closed again and again: [P4H-006](#p4h-006-integrated). **A folder** opened, indexed and closed: [49 to 50 MiB, not growing](#p4h-009-memory).
- **Embedded code**: its results go when the file closes or the extension that reads it is turned off.
- Project models read from tools (256 at most) are not kept across restarts.

### Tests {#p4h-011-tests}

New for limits without one: undo, embedded colours, decorations, folding, ignore rules, unused stores and downloads. Seven stores with the same code each now share one that is tested (`bounded.rs`). The page cache is the engine's own.

### Not done, and where it goes {#p4h-011-open}

To [P4H-017](#p4h-017-carried): what a profiler or a counter collector adds to the program it watches, what the catalogue of recommended extensions costs, and the memory of the agents' and skills' pages. Figures from Windows and macOS: none.

### With Sorite itself {#p4h-011-cli}

Session 42 through the persistent CLI asked who copies whole lists: 10 calls, 5 refused, 14 s of waiting. A search and the references of `task_runs` led to the toolbar, which reading the state's fields had not shown. What failed: four calls used `text` where the tool wants `query`, and the answer named the right field. One question for references ran into its time limit while rust-analyzer still read the project; a little later it took 0.13 s.

### Checks on the three systems {#p4h-011-ci}

Extended run [52425876386](https://github.com/rowan-smith/Sorite/actions/runs/52425876386) on `2c97fbc5`: the Rust tests and every real tool passed on Linux, Windows and macOS. In the first attempt "WebView candidate (macos-latest)" failed: after the window had closed, two of four WebKit helpers were still there. The second attempt passed. **The cause is not known.** [P4H-014](#p4h-014-once) repeats that check many times.

## P4H-012: binary and archive size {#p4h-012}

Done on 2026-12-29. Development VM as in [P4H-001](#p4h-001-conditions). How it is built: [packaging](../development/packaging.md).

### What changed {#p4h-012-fixed}

| Linux x86_64, native workbench | Before | Now |
|---|---|---|
| The program | 433.4 MB | **101.6 MB** |
| Its archive (`.tar.gz`) | 116.2 MB | **37.5 MB** |
| What a stack trace needs, in an archive of its own | in the program | 78.5 MB |
| Folders of the building machine in the program | Yes | None |
| Memory, one small file | 169.4 MiB | **135.7 MiB** |
| Start until usable, nothing read before | 185.6 ms | **160.3 ms** |

- `tools/packaging/release_build.py` builds the development archives of both workbenches on all systems.
- A crash prints its version, commit and target, and addresses. `release_build.py trace` turns them into functions and lines. The build fails when that does not work ([how](../development/packaging.md#crash-traces)).

### Code that lies together {#p4h-012-order}

52 of the 62 MiB of code were in memory with one small file open. Recorded with `valgrind`, starting, typing, an idle folder, a terminal and a search need 12: 7,832 functions. They were spread over the whole program, and Linux reads 64 KiB around each page that is needed.

The linker now puts them in one place: 13.6 MiB in 13.8 MiB of pages. Nine runs in turns, the same source, the same size to the byte:

| | Without order | In order | Runs that agree |
|---|---|---|---|
| Memory, one small file, idle | 169.4 MiB | **135.7 MiB** | 9 of 9 |
| of it, pages of the program | 64.1 MiB | 30.3 MiB | 9 of 9 |
| of it, libraries / heap | 51.9 / 41.5 MiB | 51.9 / 41.5 MiB | the same |
| Start until usable, cold | 185.6 ms | **160.3 ms** | 9 of 9 |
| Start until usable, warm | 94.6 ms | 94.0 ms | 7 of 9 |
| Typing in a 100 KB file: highest memory | 173.4 MiB | 139.4 MiB | 9 of 9 |
| Typing: interface work for a key, median | 1.19 ms | 1.17 ms | 8 of 9 |

Only Linux. The list is written down ([how it is made anew](../development/packaging.md#code-order)). `test_code_order.py` links a real program with it.

### Two builds of one commit {#p4h-012-same}

The same source, built in two folders with nothing reused between them: both programs have SHA-256 `b7f49401e43746f58b24aecc48cbb05002df5c110ccb1f00e07022c88f0535a7`, with the ordered code. Before the order was added the comparison held as well. The preview host is the same only when it is built in the same folder; [why](../development/packaging.md).

The archives name the digest of each program. Two runners of CI: [below](#p4h-012-ci).

### Tried and left {#p4h-012-measured}

| What | Program | Why not |
|---|---|---|
| Less optimisation (`s`) for 26 crates that do not run while typing | 98.6 MB | 3 % smaller; the interface pass while typing took 2.6 % longer, nine of nine runs |
| `O2` for the same | 100.9 MB | Under 1 % |
| Optimising the whole program as one (`fat`) | not built | More than the 15 GB of the machine |
| Joining equal functions (`--icf=all`) | 104 bytes smaller | Nothing to gain |
| A build without AI | about 3 to 4 % smaller | 119 files refer to it; a second product to test for that |
| `xz` instead of `gzip` | archive 25.2 MB | A third smaller. The development archives stay `gzip`, which every system opens; for [P4H-015](#p4h-015) |
| Without the dictionaries for Thai, Khmer, Lao and Burmese | 3.1 MB smaller | Lines in these languages would break inside words |

**What the program is made of**, as loaded: code 65.3 MB, constants 27.0, unwinding 7.1, relocations 2.2. The largest parts are the core (17.6 MB), the C# grammar (7.2), the window (6.6), the C++ grammar (3.4), extensions (3.4), line breaking (3.1), the TypeScript grammar (2.9). `tools/perf/size.py` prints this for a build. A grammar's table is read from disk only when a file of that language opens.

### The WebView workbench grew {#p4h-012-webview}

33.5 MB at the end of Phase 2.5H, 61.9 MB in Phase 4, both without debug information. It contains the same core: the core itself grew by 5.4 MB, new grammars added 4.7, toolchains, extensions and schemas 3.0, language crates 4.0, the interface 2.1, the credential store 1.9. No part of it is unused by accident; it follows what the core can do.

### With Sorite itself {#p4h-012-cli}

Session 45 through the persistent CLI asked what text the program embeds and who uses the line breaking tables: 8 calls, 1 refused, 107 s of waiting. The searches took 0.1 to 0.4 s and showed that embedded files are descriptions and queries, not pictures. That `icu_segmenter` has no user in our own code was right, and only `cargo tree` told who brings it. What failed: beside a release build rust-analyzer was not ready after two waits of 45 s. A question for references then ran out of time, and the next answered in 0.3 s and said that it may be incomplete.

### Not done, and where it goes {#p4h-012-open}

- **Installers and what is published**: P4H-015.
- **Code order on Windows and macOS**: their linkers can do it too. Not tried, because there is no machine to measure it on.
- **Start and memory of the smaller program on Windows and macOS**: not measured.

### Checks on the three systems {#p4h-012-ci}

The development builds of all systems were made this way in extended run [52447463161](https://github.com/rowan-smith/Sorite/actions/runs/52447463161) on `f8f7abec`, and all of them were built and started. The measurement kit then failed on Linux and Windows: it found two archives where it expected one, the program and what a stack trace needs. It now takes the first. With the ordered code, extended run [52461041497](https://github.com/rowan-smith/Sorite/actions/runs/52461041497) on `e542720b` built and started the programs for Linux and Windows. **The Linux program was then built again on the development VM, in another folder and on another machine, and is the same byte for byte**: 101,626,920 bytes, SHA-256 `cca28609243b9e1f2d4ec9262227b61fc95437d72cae69d0c6e37e85c84c2e8a`. Both use Ubuntu 24.04 with the same compilers; another system was not tried. The Windows program has 107,737,600 bytes and was built once. The two macOS builds got no machine in time in that run; the one for Apple processors was built in [52488421433](https://github.com/rowan-smith/Sorite/actions/runs/52488421433), the one for Intel processors again got no machine.

## P4H-013: open security limits {#p4h-013}

Done on 2026-12-29 on Linux (development VM as in [P4H-001](#p4h-001-conditions)). What Windows and macOS say comes from CI ([below](#p4h-013-ci)).

### Defects found and corrected {#p4h-013-fixed}

| What | How it was found | Now |
|---|---|---|
| **A repository could start a program while Git only read it**, without any permission: through the address of a missing object (`ext::…`), `core.sshCommand` or `uploadpack`; the program that checks signatures in the history; a filter while conflicts were listed; a filter with a name that is not text; hooks named in the configuration (Git 2.54 and later) | `hostile.rs` configures about 40 settings and has a control for each. On the old code the program ran in nine of the cases | None runs, with Git 2.43 and 2.55 |
| **Staging beside another busy Git failed** with a message about a file | A second Git that stages without pause | Waits for the lock, compares again, then does it. Five runs lost nothing |
| **A key's text could be put together again from the search index**: the index kept every three letters of `.env` and key files | Reading how the index is stored | Files that hold secrets leave only their name; a search still reads them. Older indexes are made anew |
| **An AI key reached every task, test run and debugged program** when its variable did not look like a secret, such as `MY_PROVIDER_KEY` in our own documentation | Reading who passes variables on | A variable the settings name as a key is withheld, whatever it is called |
| **The native settings could not fill the credential store with an AI key**, though a provider could ask for it | The same | [API keys](../guides/ai.md#set-up-a-provider) in the settings: set, remove, move from a variable |
| **Docker before 29.2 on Windows starts plugins from a folder every user can write to** (CVE-2025-15558) | The open question of [DS-016](./docker-services-validation.md#ds-016-owner) | Sorite names the folder of installed programs instead |

The first one is the serious one. It needed a folder with a prepared `.git/config`. A clone does not bring one, an unpacked archive does.

### Every requirement {#p4h-013-trace}

| Requirement | Evidence |
|---|---|
| Changes by other Git processes: noticed, tried again, reported | `staging_beside_another_busy_git_loses_nothing` ([what is left](../architecture/version-control.md#threat-model-and-trusted-invocation-policy)) |
| Every setting of a repository that can run something | `hostile.rs` in the Git provider |
| Trust, over all features of Phase 3 and 4 | `untrusted_folder.rs`: a folder full of stand-in tools, every file opened, every command run. Nothing started; with permission the same folder does start them. The about 20 places that start a process were read as well |
| Separation of processes, for each system | [Evaluated](../architecture/security.md#process-separation). One change was harmless and is used: fewer variables |
| One credential service, with a way out of variables | One existed ([ADR 0091](../adr/0091-credential-store.md)). `a_key_moves_from_its_variable_into_the_store`, `a_key_the_store_refuses_stays_in_its_variable` |
| No secret in logs or shared context | `secret_scan.rs` reads the whole log at its most detailed level and every file Sorite stored. `ide-ai` tests hold the context |

### Docker's plugins {#p4h-013-docker}

`docker info` is the only command that says which engine answers, and it always lists plugins, which starts them. It runs only after the person allowed the connection. Plugins of the person's own folder do not start, because Sorite gives Docker an empty settings folder. Those an administrator installed do, as with any `docker` command in a terminal. The Windows folder above was the exception.

**Decided: stay with `docker info`.** Without it another engine at the same address would not be noticed.

### Accepted notice {#p4h-013-zbus}

RUSTSEC-2026-0724 is corrected by `zbus` 5.19.1. The exception is gone ([dependencies](../development/dependencies.md#rustsec-2026-0724)).

### Residual risks of P4-041 {#p4h-013-residual}

[The list](./phase-4-validation.md#p4-041-residual) was read again:

| Risk | State |
|---|---|
| 4 alerts in the experimental window hosts | The hosts were [removed](#p4h-017-followups) on 2027-01-01 |
| Audit and conversations without an access list of their own on Windows; owner of a pipe; names of child processes | Open, [asked](#p4h-013-owner) |
| Project in a shared folder; no home folder; the instant between check and start of a build; a late `.gitignore`; redaction knows patterns | Accepted as they were. Nothing here changed them |

### Asked of the owner {#p4h-013-owner}

Nothing of this is in the code.

| Request | Why | Without it |
|---|---|---|
| Windows: read the names of child processes | The resource view and live Java recordings know a program only by what started it | Stays as it is |
| Windows: read who owns a named pipe | A program of another user could take the name of an engine's pipe first | The engine's own id is compared, which an impostor could copy |
| Windows: an access list of their own for the audit and stored conversations | They have that of the settings folder | Safe while that folder is the person's own, as it is by default |
| Linux: the close-on-exec call of E-07 in the extension host too | Approved only for the agent supervisor. A pipe that Sorite's starter left open is open in the host | The host can hold a pipe it has no use for ([seen in CI](./extension-management-validation.md#em-016c-checks)). No product build has the host |
| Remove the two experimental window hosts | They hold the last four dependency alerts of our own code and are not built or shipped | The alerts stay |

### With Sorite itself {#p4h-013-cli}

Session 44 through the persistent CLI asked who reads the environment and who starts a program past the supervisor: 10 calls, 2 refused, 16.4 s of waiting. Text search answered both in half a second: outside tests, only the supervisor and the search for tools read all variables, and no product code of the core starts a program directly. References of `inherited_environment` gave the three places that pass variables on. What failed: the first question for references was asked before the file was opened, and the second ran into its limit while rust-analyzer loaded. A search over the whole project stops at 32 MiB, which our recorded measurements reach.

### Checks on the three systems {#p4h-013-ci}

Extended run [52447463161](https://github.com/rowan-smith/Sorite/actions/runs/52447463161) on `f8f7abec`: the Rust tests passed on Windows and macOS, and every real tool, the WebView workbench, the extension host and the preview host on their systems. "Rust (Linux)" is **not** a pass of that run: its tests had all passed, then the disk was full and the machine was lost during the checks in a real window. That step now makes room first. The same tests and the checks in a window passed on Linux in push run [52446870267](https://github.com/rowan-smith/Sorite/actions/runs/52446870267), whose macOS job was cancelled without a machine.

## P4H-014: reliability and data integrity {#p4h-014}

**Done 2026-12-29, for the owner's review.** Development VM as in [P4H-001](#p4h-001-conditions).

### Damaged files {#p4h-014-stores}

`store_damage.rs` works through a folder, then damages each file Sorite keeps in five ways: empty, half, noise, zeros, one bit. It covered the files of the editor. Now it also covers secrets, services, extensions, tools and what was put away. It found:

| Found | What could happen | Now |
|---|---|---|
| A damaged `credentials.toml` was replaced by a new one, with a new number | The secrets stayed in the system's store but could not be found again, and nothing was said. Without a store, Sorite then used the weaker private file | The number and names that are still readable are used, a copy is kept, the person is told, and the weaker file is never chosen because of damage |
| **A lost list of installed extensions** started its numbers again | The next extension found could get the permissions that another one had been given. Needs the list to be lost while the file of permissions is whole | Numbers continue after every one that a permission was given to |
| `toolchains.toml` and `extension-suggestions.toml` were replaced by the next choice | All earlier choices gone; for suggestions without a word | A copy first, and it is said |
| The two files of extensions, the note of the first start and downloaded schemas were not written to the disk before they got their name | A power cut could leave an empty file | Written first |

What happens with each file: [damaged files](../architecture/lifecycle.md#damaged-stores).

### What a run left when Sorite ended {#p4h-014-left}

A command run in a service creates things there and removes them at its end. When Sorite was killed in between, they stayed and nobody knew. Each run now writes down what it is about to create, on the disk, before it creates it. The next start looks once, in the place the connection still leads to, and offers to remove what is still there, one line for each thing. Nothing is removed without the person. Password folders of a crash go by themselves.

Tested with a real engine by killing a real process (`what_a_killed_sorite_left_is_offered_at_the_next_start`), and in the window (`what_an_earlier_run_left_is_removed_from_its_notification`).

### Tests that failed once {#p4h-014-once}

None of these was explained when it happened. No limit was changed. **What did not fail again stays unexplained**: hundreds of passes make it rare, not solved. The manual job "Reliability" runs them many times over on each system ([`repeat.py`](https://github.com/rowan-smith/Sorite/blob/main/tools/ci/repeat.py)).

| Test | Where | Repeated |
|---|---|---|
| `the_branch_selector_follows_the_repository` | Windows | 100 times: a program left behind in 6, **a fault of Sorite**, corrected [below](#p4h-014-paused). None of 100 since. Linux and macOS 0 of 100 |
| `an_agents_build_is_approved_from_the_agents_window` | Windows | 0 of 60 failed on Windows, Linux and macOS (run [52519026659](https://github.com/rowan-smith/Sorite/actions/runs/52519026659)), and again on Windows after the correction below |
| Hostile messages to the WebView host (limit 20 s) | macOS | 0 of 200 failed (2.0 to 5.7 s each, run [52511729711](https://github.com/rowan-smith/Sorite/actions/runs/52511729711)). Linux and Windows 0 of 200 as well (run [52460844812](https://github.com/rowan-smith/Sorite/actions/runs/52460844812)) |
| Two of four WebKit helpers left after the window closed | macOS | 0 of 25 failed (4.1 to 7.0 s each, same run). Linux and Windows 0 of 25 |
| The WebView window check ended with status 1 at its last step ([before](./phase-4-validation.md#p4-041)) | Linux | 0 of 25 failed twice (12.8 to 31.5 s each, runs [52460844812](https://github.com/rowan-smith/Sorite/actions/runs/52460844812) and [52519026659](https://github.com/rowan-smith/Sorite/actions/runs/52519026659)) |
| WebView kept 166 MiB (limit 80) | Linux | Failed again on 2026-12-31 and is **explained**: [not collected yet](#p4h-019-webview) |
| AI workbench first opened after 57.8 ms (limit 50) | Windows | Not repeated. The test says which part took how long |

**A new one, explained.** In extended run [52461041497](https://github.com/rowan-smith/Sorite/actions/runs/52461041497) on `e542720b`, `debugpy_attaches_to_a_listening_program_and_detaching_leaves_it_running` failed on Linux: "nothing is listening". The test had looked for a free port and waited until somebody listened there. A program that another thread starts at that moment holds a copy of the test's own socket for an instant, and the test took it for the debugger's. Two facts support this: it failed 0.14 s after the debugger's first line, which needs 0.23 s on a faster machine before it listens; and a small program that only opens and closes a port while others start saw its closed port still open in 30 of 13,755 tries, never without the others. The test now waits until its own port is free. **A fault of the test, not of Sorite.**

In the same run the Windows job passed every test and was then cut off at its limit of 60 minutes, in the check after them. That was the third time (also 52415963596 and 52432150348). The limit stays; the code checks and the product build of agentic debugging are now a job of their own.

**The optimised crash tests found nothing to run with.** Run [52460844812](https://github.com/rowan-smith/Sorite/actions/runs/52460844812) is the first that ran them optimised in CI. The tests of the hardened paths and of service runs failed there, on Linux and macOS alike, because two helper programs (a stand-in language server and a program for tasks) were missing: the tests build them when they are absent, but unoptimised, into another folder. The other optimised tests of damaged files, transactions and stores passed. The job now builds both first. On the Linux VM the two suites then pass optimised, 2 of 2 and 28 of 28.

### A program left behind, paused {#p4h-014-paused}

In run [52460844812](https://github.com/rowan-smith/Sorite/actions/runs/52460844812) the repeated branch selector test did not end for five hours on Windows. The repeat tool now ends such a pass, counts it as failed and lists the programs that run. In run [52519026659](https://github.com/rowan-smith/Sorite/actions/runs/52519026659) the test itself passed all 100 times, and in 6 of them **a `git.exe` started by Sorite was still there after Sorite had ended**: always the last one it had started, and it never went away. It held the output of the program that ran the tests, which therefore waited for ever.

On Windows Sorite starts a program paused, puts it into its job and then lets it run ([ADR 0102](../adr/0102-agent-process-containment.md)). When Sorite ended between the first and the last step, the paused program stayed, with the folder it was started in. That was known for a crash. **It also happened when Sorite was closed normally** while a background thread was starting Git.

Closing now starts nothing more and waits for starts in progress, for at most five seconds (`Supervisor::close`). Programs that run already are treated as before. The test `a_program_that_ends_while_it_starts_others_leaves_none_behind` ends a program 20 times while eight threads start others. A crash can still leave one paused program behind, which has run nothing.

Before the correction, a second run ([52511729711](https://github.com/rowan-smith/Sorite/actions/runs/52511729711)) left one behind in 9 of 100 passes. **With it, the same 100 passes left nothing behind** (run [52533116970](https://github.com/rowan-smith/Sorite/actions/runs/52533116970) on `cd52e6ee`, 1.3 to 2.0 s each; before, the slowest took 19.8 s).

The same was seen once with another program: in run [52519026659](https://github.com/rowan-smith/Sorite/actions/runs/52519026659) a paused `clangd --version` stayed behind in 1 of 200 passes of the hostile messages on Windows, and in none of 200 since (run 52533116970). The WebView window ends its session before it exits, so the correction covers it. The test did not, and now does.

Whether this is also why `the_branch_selector_follows_the_repository` failed once before is not known: the branch selector's failure was another one, a `git checkout` that ended with an error.

### Giving way from the first instant {#p4h-014-priority}

`a_tree_that_gives_way_does_so_with_its_descendants` failed once on Linux (run [52559239977](https://github.com/rowan-smith/Sorite/actions/runs/52559239977)): the program had the lower priority, one it had started had not. **A fault of Sorite.** A build gives way to the editor ([P4H-010](#p4h-010)), and its priority was lowered just after it ran; what it was starting at that moment was missed and kept normal priority. The old test did not fail in 1,232 passes here. The new one starts eight programs at once, and without the correction failed at its first try, three times of three.

On Linux the program is now started by a thread that has the lower priority, and inherits it (`platform::yielding`); the same for the programs of agents, `an_agents_tree_gives_way_from_its_first_instant`. On macOS a thread has no such priority of its own: the short gap stays there. Windows sets it before the program runs.

### Long sessions {#p4h-014-long}

**The core, four hours, optimised, with a language server.** Files opened, edited, saved and closed, searches, a terminal and a task, Git, a conversation, settings, the server stopped and started (`soak.rs`, CI runners). Private memory in MiB, the middle value of each half hour; macOS counts what the process holds in all, because it tells nothing about private memory.

| System, run | Rounds | Half hours 1 to 8 | Files, threads, programs |
|---|---|---|---|
| Linux, [52511729711](https://github.com/rowan-smith/Sorite/actions/runs/52511729711) | 153,115 | 16.8, 16.9, 17.0, 17.1, 17.1, 17.1, 17.1, 17.4 | The same early and late |
| Linux, [52533116970](https://github.com/rowan-smith/Sorite/actions/runs/52533116970) | 214,439 | 16.8, 17.0, 17.1, 17.1, 17.2, 17.2, 17.2, 17.2 | The same |
| Windows, 52511729711 | 74,794 | 15.2, 16.2, 16.8, 16.8, 17.5, 17.5, 18.0, 18.0 | The same |
| Windows, 52533116970 | 62,411 | 17.5, 17.8, 18.0, 18.4, 18.8, 18.9, 19.0, 19.2 | The same |
| macOS, 52533116970 | 183,396 | 39.8, 39.8, 39.9, 39.9, 39.9, 39.9, 40.0, 40.0 (in all) | The same |

**On Windows it still rises a little, and that is not explained:** by 1.7 and 2.8 MiB in four hours, about 30 to 40 bytes for each round, slower towards the end. The same work is level on Linux and macOS, which speaks for the system's allocator and against something Sorite keeps, but nobody looked inside. The very first sessions of this kind (run 52460844812) do not count: they ran without the server, and the test now refuses to start without it.

**In a real window, eight hours, Linux.** The scripted session `soak` on the development VM with software drawing: large files switched and edited, 36 files opened and closed in each round, a search, terminal output, another folder and back (`tools/perf/soak.py`).

| Program | Time | Rounds | Private memory in MiB, middle value of each 250 rounds |
|---|---|---|---|
| Before the correction below | 8 h 10 min | 2,055 | 85.4, 87.7, 89.2, 90.7, 91.0, 93.7, 94.5, 94.9, 95.1 |
| With the first correction | 8 h 10 min | 2,035 | 85.2, 86.0, 86.5, 87.1, 87.6, 87.9, 88.2, 88.4, 88.6 |
| With both | 3 h | 770 | 85.1, 86.0, 86.4, 86.3 |

All three ended without an error, with 16 open files, 27 threads and no program left, early and late. What is left of the rise is 3.4 MiB in eight hours, 1.5 of them in the second half. Logs that fill up to their limit explain part of the first half, the popups [below](#p4h-014-second), which the first corrected program still had, about half of the second. The rest was not broken down. Three hours are too short to show what the second correction alone saves. Times at the end of the first session cannot be compared with its start: other sessions and builds ran on the machine by then.

**What grew.** Private memory rose the whole time: by about 4 MiB in the first hour, 5.5 MiB in three. A second session recorded every allocation (heaptrack, a build with the C library's allocator) and was stopped after 15 rounds and again, in a twin, after 76. Memory really in use was 72.8 and 73.5 MB. Most of the difference were logs that keep their latest lines up to a limit, and the audit list. The first reading of it, "no leak", was wrong: the largest single entry, 0.2 MB, was a table of the window toolkit that never gets smaller.

**The leak.** egui keeps the id and place of every control that could ever take the keyboard, and drops the old ones only when an arrow key moves the focus. An editor and its tab have ids of their own for each document, so every opened file left six entries behind for as long as the program ran. In a test, 72 files opened and closed made the table grow from 270 entries after the first 12 to 630. Sorite now tells egui after each pass which controls are gone (`apps/desktop/src/focus_ids.rs`; egui itself is unchanged). The same test, `closed_files_leave_nothing_behind_in_the_window`, now finds the same number after every round, for this table, the areas and the toolkit's table of states.

#### A second, small one {#p4h-014-second}

Two more recordings of the corrected program, of 40 and 66 minutes, compared what is in use at 60 moments. Within the longer one it rose by 0.4 MB. 0.3 MB of that is the output log, which keeps at most 2,000 lines of each channel and was not full yet. The rest came mostly from the popups at the caret (suggestions, a hover asked for with the keyboard, help with parameters). Each had an identity of its own for every file, and egui keeps an area and a layer for ever: about 0.6 to 0.9 KB for each file with such a popup. They now have one identity each. `suggestions_leave_nothing_behind_in_the_window` finds the same number of layers and areas after every file; with the old identity it counts one more each time.

### With Sorite itself {#p4h-014-cli}

Session 46 through the persistent CLI asked which files are replaced without being flushed first: 6 calls, 1 refused, 101 s of waiting, 100 of it for rust-analyzer. Three text searches of 0.1 to 0.4 s gave the whole list, and two product files on it were wrong (the note of the first start, downloaded schemas). What failed: rust-analyzer was not ready after two waits of 45 s on 3,300 copied files, and the question for references was refused for that reason. The answers came from text search alone.

### Requirements {#p4h-014-requirements}

| Requirement | Evidence |
|---|---|
| Fault injection on the optimised build, each system | The job "Reliability" on Linux, Windows and macOS (runs [52519026659](https://github.com/rowan-smith/Sorite/actions/runs/52519026659), [52533116970](https://github.com/rowan-smith/Sorite/actions/runs/52533116970)): damaged files, interrupted saves, crash recovery, hardened paths, runs in a service |
| Sessions of eight hours with memory, handles and processes | [Long sessions](#p4h-014-long): eight hours in a real window on Linux, four hours of the core on Linux, Windows and macOS |
| Recovery from damaged configuration and stores | [Damaged files](#p4h-014-stores) and [what happens with each](../architecture/lifecycle.md#damaged-stores) |
| Left over in a service after a crash; password files | [What a run left](#p4h-014-left) |
| Failures seen once | [Repeated](#p4h-014-once). A cause is named only where one was found |
| No unbounded growth | Two leaks [found and corrected](#p4h-014-long). Level on Linux and macOS; on Windows a small rise is left |
| Functional, security and accessibility regression | Extended runs: Rust tests, the window's accessibility tree, hostile extensions, `unsafe` check, licences and advisories |

### Not covered {#p4h-014-open}

- **No window session of hours on Windows or macOS.** The session program reads Linux figures; there the hours were spent by the core without a window.
- **The small rise on Windows** in the core sessions has no explanation yet ([figures](#p4h-014-long)).
- All figures come from virtual machines and CI runners, none from a physical machine.
- What failed once and did not come back stays unexplained ([list](#p4h-014-once)); two of them were not repeated.
- What happens when the power fails was not tried. Files are written to the disk before they get their name, and that order is tested.

Extended run [52570328156](https://github.com/rowan-smith/Sorite/actions/runs/52570328156) on `f1fe3b2b`, the code of this report: **everything passed on Linux, Windows and macOS**, with all real tools. Two macOS jobs, the Rust tests and the extension host, had no machine at first and passed when they were started again.

### Asked of the owner {#p4h-014-owner}

**Answered on 2026-12-31.** P4H-014 is **accepted with the findings above still open**; P4H-015 to P4H-018 go on. It is not a claim that memory never grows or that every system is reliable in full.

| Asked | The owner's answer |
|---|---|
| Accept P4H-014 and continue | Accepted, with the requirements below |
| Extensions with code, off everywhere | Accepted as an experiment ([EM-018](./extension-management-validation.md#em-018-owner)) |
| Search index on by default | Approved, with [requirements](#p4h-009-default) |

#### What stays required {#p4h-014-required}

| Requirement | Where |
|---|---|
| Find out why the core's memory rises on Windows, with measurements of allocations and of the heap that tell live memory from memory the allocator keeps | P4H-019 |
| Window sessions of hours on Windows and on macOS | P4H-019 |
| The whole eight hours on Linux again, with both corrections of the window | P4H-019 |
| Keep what failed once and is unexplained, with its instruments ([list](#p4h-014-once)) | P4H-019, and every extended run |
| Windows: Sorite ends abruptly while a program is being created paused | P4H-019 |
| The long sessions become part of later regression testing | P4H-019 |
| Physical machines and loss of power | [FINAL-000](../testing/remaining-verification.md) |

The change impact analysis and language servers that load less ahead stay off; the owner said so again.

As it was asked:

| # | Question | Recommended |
|---|---|---|
| 1 | Accept P4H-014 with [what it does not cover](#p4h-014-open), and continue with P4H-015 to P4H-018 (model runs of 018 need their own approval) | Accept |
| 2 | Accept code of extensions as built, off everywhere ([EM-018](./extension-management-validation.md#em-018-owner)) | Accept |
| 3 | Search index on by default ([measured](#p4h-009-text-index)): searches 4 to 5 times faster, for 1.1 to 1.6 times the size of the source on disk | On |

Nothing below changes without a word from the owner, and nothing waits for it: language servers that load less ahead stay an experiment ([P4H-010](#p4h-010)); the readings of memory and battery on Windows and macOS stay missing ([P4H-009](#p4h-009-signals)); the [five requests of P4H-013](#p4h-013-owner).

## P4H-015: how Sorite could be distributed {#p4h-015}

2026-12-31. **Design only.** Nothing was signed, published, bought or registered, and no account or key exists. The result is [ADR 0120](../adr/0120-distribution-architecture.md) (proposed) with **eleven decisions for the owner**, each with a recommendation and its cost, and the draft page [Releasing](../development/releasing.md).

**The answer in short:** an installer for one person on Windows, a signed and notarised app on macOS, `.deb` and an archive on Linux; about 220 to 400 USD a year for signatures; updates only as a signed notice the person turns on; no server for crash reports; no bundled tools except Sorite's own 34 KiB Roslyn extension.

Found, and to be settled before a first release:

| Finding | |
|---|---|
| **Builds for Linux need glibc 2.39.** They do not start on Debian 12, Ubuntu 22.04 and RHEL 9 | Read from the program's version table; now in [limitations](./limitations.md). Needs a build against an older system |
| **The native archive named licences without their texts** | Corrected: 26 crates without a licence file of their own are named with their authors |
| **Actions of others are named by a tag**, all 17 | A tag can be moved. To be pinned before a key is near CI |
| **Free signing for open source does not fit** while Sorite keeps commercial licences open | SignPath Foundation excludes them |
| **Azure Artifact Signing depends on the owner's country**: individuals only in the USA and Canada | The owner knows which applies |
| **The Cyber Resilience Act** concerns Sorite as soon as it is sold | Needs legal advice first |

Built as evidence that the design works:

- **A bill of materials** in each native archive (CycloneDX 1.6). Linux with the preview host: 583 parts, 536 of them others'. It passes the format's own schema, two runs give the same bytes, and the same tool works for Windows and macOS targets. Checks: `tools/ci/test_sbom.py`.
- **All licence texts** in the native notices, each once. The archive grows by about 0.1 MB.
- **A missing system library is told plainly** (A-6). A release build started with the library hidden wrote only this, with status 101 and no list of addresses:

  ```text
  sorite: a system graphics library is missing. On Debian/Ubuntu install libxkbcommon-x11-0 libx11-6 libgl1 (see the Getting started documentation).
  (Library libxkbcommon-x11.so could not be loaded.)
  ```


| Required | Where |
|---|---|
| Installers, signing, notarisation, formats, removal, updates and the way back, channels | ADR 0120 with options, costs and duties |
| Crash reports and symbols | [ADR 0120](../adr/0120-distribution-architecture.md#crashes) |
| Supply chain, notices, SBOM, checksums, verification | [ADR 0120](../adr/0120-distribution-architecture.md#origin), built where it needs no approval |
| Bundled tools, offline packs, the Roslyn file | [ADR 0120](../adr/0120-distribution-architecture.md#tools) |

Not verified: no installer was made, and no signature, notarisation, store or update was tried. Prices and rules come from the pages named in the ADR. Statements about law are not legal advice.

## P4H-016: is the way Sorite draws still right? {#p4h-016}

2026-12-31. **Recommendation: keep it.** The native workbench with egui, glow on Linux and wgpu on Windows and macOS, and pages in a process of their own ([ADR 0044](../adr/0044-native-workbench-and-editor.md), [ADR 0045](../adr/0045-initial-renderer-and-caret.md)). No figure of Phase 4H points to a limit that another toolkit or renderer would lift. No prototype was made and no ADR changes.

All figures are from the virtual machine: 4 processors, Ubuntu 24.04, Mesa 25.2.8 drawing in software. **Nothing here is evidence for a real graphics card**, a high-resolution screen or battery life; those stay under FINAL-000.

### The very long line {#p4h-016-longline}

[The block after P4H-008](#p4h-008-block) left it open. A profile of the main thread showed 82 % of the time in one place: after every key the editor read the whole line of 1 MB again, from its start to the caret, to know what direction the text runs in and what is open there.

Now the editor keeps what it learnt from the text **before** the change. The document says where its text first changed since a revision (`Document::first_change_since`, the last 64 changes); the view drops what depends on text after that. Words are also read at once instead of letter by letter.

| A line of 1 MB, four runs in turns | Before | Now |
|---|---|---|
| Type a character: median / p95 | 14.1 / 15.0 ms | **6.7 / 7.7 ms**, 4 of 4 |
| Go to its end | 14.2 ms | **11.5 ms**, 4 of 4 |
| Open it | 16.3 ms | 16.1 ms, no clear difference |
| Processor time of the main thread | 0.54 s | 0.17 s |
| Memory at the end | 186 MiB | 197 MiB |
| Memory after 15 s of rest (an extra run) | 180 MiB | 182 MiB, no clear difference |

The higher memory right after the last key is a matter of when it is read: the run ends sooner, before free memory is given back.

These builds are without link-time optimisation, so they are not to be held against the release figures of [the block](#p4h-008-block). **What made the line 0.5 to 0.8 ms slower during Phase 4H is still not known.** One suspicion, the shared font data, was tested and is not it. The two figures stay workloads of the comparison in P4H-017.

What makes the short cut safe:

- `what_is_kept_over_an_edit_equals_a_fresh_look`: after random edits in text of both directions, with isolates, overrides, brackets and tabs, the picture equals that of a new view. 3,600 looks once; 36 in every test run.
- `a_late_character_that_decides_an_isolate_is_not_forgotten`: a letter 32 KB further on can turn the text before it round.
- `an_edit_far_into_a_long_line_does_not_scan_it_from_its_start`: under 100 KB read for a letter at the end of 1 MB.
- `a_scan_by_words_equals_a_scan_by_characters`, 2,000 random texts.
- Three of the four conditions were taken out one after the other, and a test failed each time. No test sees the fourth, the script that punctuation at the start of a line is shaped in: leaving it out changed no picture.
- Another document in the same view, or a change longer ago than 64 changes, starts afresh as before.

### Where the memory of drawing goes {#p4h-016-memory}

Heap in use with one small file, idle (Valgrind massif, C library's allocator): 53.7 MiB.

| | MiB |
|---|---|
| **The software graphics driver** | **44.2** |
| Glyph atlases: two of Sorite's at 1 MiB each, egui's at 2 MiB | 4.0 |
| Everything else of the interface and the core, named | 1.7 |
| Too small to be named | 3.8 |

Another 47.4 MiB are pages of the driver's libraries, of 166 to 170 MiB in all. **So more than half of an idle window's memory on this machine is Mesa drawing in software**, which a machine with a graphics card should not need in this form. What it needs instead has not been measured.

The 10.5 MiB of [EM-015](./extension-management-validation.md#em-015-memory) were such driver allocations and resident interface code. Of what Sorite itself holds, 4 MiB could be touched, about 1.5 of them by starting egui's atlas smaller, which egui does not offer. **Nothing was changed: there is no measured cause worth it.**

**How the atlas grows**, scrolling through text at a window of 1,600 × 1,000:

| Text | Size of a letter | Glyphs | Atlas | A frame, mean |
|---|---|---|---|---|
| Source code | 15 / 22.5 / 30 px | 120 | 1 MiB | 1.2 / 0.8 / 0.6 ms |
| 6,000 different Chinese characters | 15 px | 6,010 | 8 MiB | 18 ms, all glyphs new |
| the same | 22.5 px | 6,010 | 16 MiB, its bound | 17 ms |
| the same | 30 px | 1,690 after one clearing | 16 MiB | 16 ms |

The bound holds, and clearing works. An atlas that has grown stays grown while the window is open: at most 16 MiB, reached only with thousands of different characters.

### Held against the aims {#p4h-016-aims}

| Aim | What Phase 4H shows | Limit that needs another way of drawing? |
|---|---|---|
| Speed | A key in a file of 100 KB: 1.4 ms of work; in 10 MB: 7.3 ms; a tool window: 5.9 ms ([baseline](#p4h-001-baseline)) | No |
| Memory | Above | None on this machine; not known for real cards |
| Rest | No frames are drawn while nothing changes; the caret is steady in software, and on a graphics card blinks for 10 s after input (ADR 0045) | No |
| Accessibility | One tree for the whole window through AccessKit | No. Screen readers on real systems: FINAL-000 |
| Text and input methods | Both directions, clusters, ligatures and long lines are tested against whole lines | No. Real input methods: FINAL-000 |
| Upkeep | One interface library, one text library; three advisories this phase, all in the D-Bus path of accessibility and fixed by updates | No |
| Extension | Contributed views are data drawn by Sorite; pages run apart | No |

### What else could be done {#p4h-016-options}

| Option | Cost and risk | When to look again |
|---|---|---|
| **Go on improving what is measured** | Small, as above | Now, and in P4H-017 |
| Upload only the changed glyphs instead of whole rows | Small | If a real card shows slow frames while new glyphs come |
| Editor drawn by a renderer of its own | Weeks; both renderers, pictures and accessibility to be proven again | If real 4K screens miss a frame |
| Another toolkit (Slint, Iced, GPUI) | Months; every view again, accessibility and input methods from the start | Only with a limit of egui that is measured and cannot be lifted |
| Workbench in a WebView with a native editor | Months; more processes and memory ([ADR 0044](../adr/0044-native-workbench-and-editor.md)) | Not on this evidence |

### For the owner {#p4h-016-owner}

Confirm that the way of drawing stays, with physical machines as the one open test of it. Nothing waits for the answer.

## P4H-018: preparing the comparison of agents with and without Sorite {#p4h-018}

Prepared on 2026-12-31. **No model was run, nothing was paid and nothing was sent to a provider.** So there is no result about agents here, and none is claimed. The method is in the [specification](./agent-effectiveness-benchmark.md).

### What was added {#p4h-018-what}

| Part | What it does now | How it was checked |
|---|---|---|
| Tasks in real projects | A cookie that goes wrong in Requests (fault put in by `start.patch`), `--min-filesize` through three layers of ripgrep, a rename through ripgrep's crates. With the five small ones: eight | `bench.py check --run`: every hidden check fails on the start state and passes with the reference solution; the projects' own tests pass both times. 60 s |
| Container for the agent | Pinned system and Rust; no network, no rights, a system it cannot write to; only its workspace and statement inside | A test tries to reach the network, to write to the system and to find the hidden checks |
| Sorite in that container | Window on a hidden display, rust-analyzer included, without a network | A scripted client made six calls about ripgrep over MCP. rust-analyzer was ready after 9 s |
| Cold and warm start | Sorite may read the workspace before the agent's time begins; the record says so | The first question about a symbol: nothing found yet when cold, the right two places in 0.02 s when warm |
| Measures | Bytes of each tool's answers, the tool whose answer first named each changed file, tokens read from the provider's cache | From made-up transcripts of the documented form. No real one exists yet |
| Statistics | Refuse to mix cold with warm, containers, and trusted with untrusted workspaces | Unit tests |
| Scripted cases without a model | Six, of them two for the shorter project answers | All correct, 10 to 125 ms |

**Found by trying it, and corrected:**

- `xvfb-run` puts errors into the output, where the protocol runs. A client in the container failed at the first line. They go to a file now.
- The first warm start was not warm. The runner stopped Sorite before its index was finished, and the adapter kept the index in the folder it deletes. Now the runner asks until the index is finished, and a trial stops if it never is. Settings and trust are still written new for each instance.
- A hidden check left its own test in the project, so that the project's tests failed at the start.

### Changed in Sorite itself {#p4h-018-product}

- **`sorite.project_info` can be narrowed**, for every agent. `summary` gives one line for each project; `project` gives one project by its id, or by a path only the package there. A list too long for one answer becomes the summary, where it was cut in the middle. Tasks are no longer listed twice. In this repository:

  | Question | Before | Now |
  |---|---|---|
  | All projects | over 30 KiB, cut | 3.2 KB |
  | The crate `ide-sys-job` | over 30 KiB, cut | 1.1 KB |
  | The crate `ide-core`, with its many tests | over 30 KiB, cut | 31 KB |

- **Text search of an agent**: pictures no longer use up what it may read of text. The first form gave them an allowance of their own of 64 MiB; it was [replaced](#p4h-019-search) the same day.
- **Tokens read from a provider's cache** are counted and shown with a run's usage, when the provider reports them.

Tests: `a_project_question_can_be_narrowed`, `files_that_are_no_text_leave_room_for_text`, `actual_usage_and_cost_are_counted_and_the_cost_cap_stops_the_run`, the adapters' usage tests.

### Repeated instructions and prompt caches {#p4h-018-cache}

Every step of an agent run sends the instructions, tools and conversation again. Anthropic's interface caches [only when a request asks for it](https://platform.claude.com/docs/en/build-with-claude/prompt-caching.md), and **Sorite does not ask**, so all of it is ordinary input there. Its price list gives 1.25 times the input price for writing to the five-minute cache, and a tenth or less for reading. OpenAI's caches by itself. What Sorite would save has not been measured and depends on the length and pace of a run. Asking for the cache changes what is requested of a provider, so it is left to the owner.

### Sorite through its own CLI {#p4h-018-cli}

Session 49, in two parts because Sorite was changed between them: 4 and 9 calls, none refused. The first showed that one crate of a Cargo workspace still brought the whole workspace; that led to the change above. The second read how a suspended start on Windows works, for P4H-019: the index named the three functions at once (138 ms) and one range held the whole reasoning (30 ms). **rust-analyzer was not ready after 90 s of waiting**, so `references` found only the declaration, and said that it was incomplete. For that question it was of no use. No saving is claimed.

### What still needs the owner {#p4h-018-owner}

1. **A first run.** It needs a model and version, the way to sign in, a limit for the cost, and consent to send the tasks' public source code to the provider. Suggested: a pilot of two tasks, both arms, twice, so eight runs, to learn the cost and the spread before a larger plan.
2. **After that approval:** an image with the client at a pinned version, and a network that reaches only the provider.
3. **Whether Sorite asks Anthropic for prompt caching.** Recommended, after the pilot has measured it.

The package stays in the queue for the runs themselves.

## P4H-019: reliability follow-ups, and four corrections by the owner {#p4h-019}

On 2026-12-31 at 11:05 UTC the owner asked for four bounded corrections before the assessment: the agents' text search, cheap answers before language servers, Linux from glibc 2.34, and the approval race that a CI run had shown. They are recorded here beside the package's own work.

### A build setting that changes at the start {#p4h-019-race}

`a_new_setting_right_before_the_start_ends_the_build` failed in the CI runs 52945425933 and 52951768060 on Linux: the build was reported as compiled, its program as unverifiable, and the test expected the build to be ended. No run called the program current. It was **both a defect of the test and a gap in Sorite**; what an approval means was not in doubt.

**The order at a start**, read in the code and now held by tests:

1. The plan is compared with what was approved. A difference refuses the build.
2. The output folder is emptied.
3. **New:** the plan's files and folders are looked at once more, right before the process is created. A difference refuses the build here too, and nothing was started.
4. The process is created.
5. They are looked at again. A difference ends the build and everything it started.
6. When the build is over, they are looked at a last time. A difference leaves the program unverifiable.

| Found | Kind | Correction |
|---|---|---|
| The test put a setting there from another thread, for a time it hoped would be long enough. On a busy runner the setting was gone before step 5 | Test | The test acts at named steps of the start, with no waiting |
| Between 1 and 4 the output folder is emptied, which can take long. A setting that appeared then was seen only in step 5, after the process had begun | Sorite | Step 3 |
| A setting that came and went between two looks left no trace | Sorite | The folders that can hold Cargo settings are compared by their time of change as well |
| A test run of an agent whose start had been ended this way could read as finished and passed | Sorite | It says `changed` and why, and verifies nothing |

**What stays apart.** That a compiler succeeded, that the build was the approved one, and that a program is current are three statements. A build that ended well after a change seen at step 6 is a successful compilation with an unverifiable program, as before.

**What can still be missed.** Between step 3 and the compiler's own reading of a setting there is a moment no look from outside can close. Step 5 catches what is still there or has left a trace in the folder's time. A file system with coarse times can hide the trace, and builds [are not hermetic](../architecture/platform/agentic-operation.md): what a build script reads from elsewhere is not in the plan.

Tests: `a_new_setting_while_the_start_is_prepared_starts_nothing`, `a_new_setting_right_before_the_start_ends_the_build`, `a_setting_nobody_saw_leaves_no_verified_program`, `tests_whose_build_definition_changes_at_the_start_verify_nothing`. No assertion was relaxed and no time limit changed.

### The agents' text search {#p4h-019-search}

It uses the text index of Find in Files, and did so before: an earlier note that it did not was wrong. What was wrong is what it did with files that the index does not rule out, or rules out in vain.

| Before | Now |
|---|---|
| A file that is no text was read whole. Pictures first used up the 32 MiB meant for text, then an allowance of their own of 64 MiB | It is left after its first 8 KiB, by the rule of Find in Files (a NUL in them). No allowance of its own; 32 MiB of text as ever |
| Files that the index rules out counted towards the 5,000 a search may look at, so a large folder stayed incomplete **with** the index | They are not opened and do not count |
| Text that is not UTF-8, and files that could not be read, were passed over in silence | Counted and named in the answer. The index lets such files through, so both ways of searching say the same (its data is built again once) |
| Stopping at the file limit said "more files not searched" | It says where it stopped, and that `folder` searches the rest |

Unchanged, and before anything is opened: sharing permission, exclusions, ignored and secret files, personal folders. Open documents are searched as edited. An index that is off, behind or damaged only costs time: the file is read. Internal agents, the command line client and MCP call the same function.

**Measured** with `cargo run --example agent_search` (ide-core), release without link-time optimisation, Linux VM with 4 cores and other work beside it, median of 7. "Read" is what the process took from files, index pages included. "Before" is commit 2f92fdff.

| Folder, word that occurs nowhere | | Time | Processor | Read | Complete |
|---|---|---|---|---|---|
| ripgrep, 900 files | without index | 10.8 ms | 12.3 ms | 3.2 MiB | yes |
| | with index | 2.7 ms | 3.1 ms | under 1 KiB | yes |
| Sorite, 292 pictures and fonts among its files | without | 106 ms | 117 ms | 32 MiB | no, says where it stopped |
| | with | 47 ms | 48 ms | 34 MiB | yes |
| Arrow, 5,400 files | without | 129 ms | 127 ms | 32 MiB | no, says so |
| | with, **before** | 71 ms | 73 ms | 41 MiB | **no**, stopped at 5,000 files |
| | with, now | 79 ms | 80 ms | 43 MiB | yes |
| Arrow four times, 21,500 files | without, before | 108 ms | 123 ms | 32 MiB | no, says so |
| | with, **before** | 61 ms | 64 ms | 41 MiB | **no** |
| | with, now | 225 ms | 225 ms | 172 MiB | yes |
| 293 files, nearly all pictures, 88 MB | before | 9.0 ms | 11.1 ms | 23 MiB | yes, after naming 160 "files larger than 256 KiB" |
| | now | 6.4 ms | 8.1 ms | 2.4 MiB | yes |

- **A common word** (`return`) ends at the 200 matches an answer holds, after 1 to 15 ms, with or without the index.
- **An unsaved word** is found in both ways, at the cost of an absent one.
- **A `.env`, a key file and `node_modules`** holding the word gave no match in either way.
- **Memory:** 5 to 27 MiB more in the process with the index on, which it has on for the person's searches anyway. Building it took 1 s (ripgrep), 15 s (Sorite), 30 s (Arrow) and 100 s (four times Arrow), once.
- **What the index costs:** nothing it rules out is read, but each file is looked up in it, and its cache is small on purpose. So a search of 21,500 files reads 172 MiB of index pages, nearly all from the system's memory. It is the price of being complete; when such folders matter, one pass over the index instead of a look for each file is the thing to try.
- The first form of this correction read the first 8 KiB twice. That showed in these figures (44 instead of 32 MiB for Arrow) and was removed.

Tests: `files_that_are_no_text_leave_room_for_text`, `text_that_is_not_utf_8_is_named_with_and_without_the_index`, `files_the_index_rules_out_do_not_count`, `the_index_changes_no_answer`, `a_large_workspace_is_searched_by_folder_or_with_the_text_index`.

### Cheap answers before a language server {#p4h-019-cheap}

In several sessions through the command line client, 90 to 130 s went into waiting for rust-analyzer where the index had the answer at once.

| Before | Now |
|---|---|
| `outline` needed the file open for analysis, so asking for it started a language server | It comes from Sorite's own parser when no ready server has the file, with unsaved text, and says so |
| A server's state was a sentence, and only for a file already opened | One word: `inactive`, `starting`, `indexing`, `ready`, `answering, completeness unknown`, `unavailable`. `project_info` with `summary` lists each server without starting one |
| A list of places said nothing when the server was ready, and nothing when a server never says how much it has read | `authoritative` only when the server had read its project from the question to the answer, with what it can still miss; else `incomplete` and why |
| Descriptions did not say what a tool costs | They name the cheaper tool and what it cannot answer. The adapter's instructions and the [dogfooding rules](../development/dogfooding.md) give the [order](../architecture/ai.md#cheapest-source) |

It is a preference. Nothing refuses a question to a language server, and text matches are never given out as references. Waiting still uses the existing `wait` of a call. Which provider answers what has not changed.

**Prepared measures** for the comparison of agents: files opened for analysis, those about which no answer by meaning followed, time spent waiting for a server, refusals, bytes of answers, with correct and other trials apart. They come from the adapter's log of its calls. No model has run, so there are no figures.

**A fault of this correction, found by [session 50](#p4h-019-cli):** the descriptions sent agents to `outline`, which was a query of Sorite's own and offered to no agent. It is now a tool for agents inside and outside. It shows names, kinds and lines of a file that `read_range` may read, under the same sharing checks. The file asked about in session 50 took 107 ms and 1 KiB, without a language server. `descriptions_name_only_tools_that_are_offered` failed without it.

**Another one, found by the [comparison](https://github.com/rowan-smith/Sorite/blob/main/tools/perf/matched_answers.py) for P4H-017:** `indexed_symbols` showed twelve declarations at most and did not say that there were more. In ripgrep `line_number` has more than that. It now shows up to 50, its limit all along, and then `(50 of 61 shown; …)`.

Tests: `an_outline_and_the_project_summary_start_no_language_server`, `waiting_ends_when_the_server_is_ready_or_the_bound_is_reached`, `SemanticUse` in `tools/ci/test_agent_bench.py`.

### Linux from glibc 2.34 {#p4h-019-glibc}

The proposal said Ubuntu 22.04 (glibc 2.35). The owner asked for 2.34, so that RHEL 9 is included. It costs little more and [ADR 0120](../adr/0120-distribution-architecture.md#linux-floor) now recommends it.

**What the programs ask for:**

| Program | Built today | Built for old systems | Built on |
|---|---|---|---|
| `sorite`, with jemalloc | 2.39 (`pidfd_spawnp`, `pidfd_getpid`), 2.35 (`hypot`) | **2.34** | AlmaLinux 9 |
| `sorite-extension-host` | not looked at | **2.34** | AlmaLinux 9 |
| `sorite-preview-host` | not looked at | **2.34** | Ubuntu 22.04 |

Besides glibc, Sorite and the extension host link only `libgcc_s`; the preview host also GTK 3, libsoup 3 and WebKitGTK 4.1. `sorite` is 102.0 MB, as before. The build takes 16 minutes with three processors. Two builds in fresh containers gave the same `sorite-extension-host`, byte for byte. `sorite` was not built twice from one commit there; that it comes out the same was shown for [today's builds](#p4h-012-same).

**Run on clean systems** (containers of AlmaLinux 9.9, Debian 12, Ubuntu 22.04.5 and 24.04.5):

| | AlmaLinux 9 | Debian 12 | Ubuntu 22.04 | Ubuntu 24.04 |
|---|---|---|---|---|
| Starts; first frame with OpenGL and with wgpu asked for | yes | yes | yes | yes |
| Accessibility tree: text, lines out of view, places of characters | yes | yes | yes | yes |
| Supervision, containment, outbound guard (118 tests) | pass | pass | pass | pass |
| Tool discovery, shell settings, tool installation (78 tests) | pass | pass | pass | pass |
| Preview host: starts, page shown, engine sandbox on | cannot start; the tab now says why | yes | yes | not repeated |

On AlmaLinux one installation test failed first. It copies `sleep` as a running program, and the container has a small script in its place. With the ordinary package `coreutils` all pass.

**Found by this: no text without fonts.** Debian 12 and Ubuntu 22.04 had no font installed. Sorite opened, its own labels were there, but the code, tabs and file names were blank, without a message. The accessibility check noticed it, because characters had no place. Sorite now uses the fixed-width font it already carries when no installed font has letters. Test: `a_machine_without_fonts_writes_with_the_bundled_one`. A second build with the correction shows the text there, and its accessibility check passes on all four systems.

**Not shown by this:**

- Containers use this machine's kernel (6.18). The kernels of the four systems were not run. RHEL 9's settings were read from its kernel package only: Landlock, seccomp and user namespaces are on.
- Real graphics drivers, a Wayland session, and a desktop with a screen reader.
- An actual `.deb`: none is built before the decision.
- The preview host ran in containers with more rights than usual, since WebKit's sandbox needs namespaces of its own. Without them it refused to start, as it should.
- HTTPS was judged from the libraries (rustls, own roots), not by a connection from each system.

### Windows: where the memory goes {#p4h-019-windows}

The [four-hour sessions](#p4h-014-long) rose by 1.7 to 2.8 MiB in the core without an explanation. A first run of 30 minutes tried the instruments (run [52951947041](https://github.com/rowan-smith/Sorite/actions/runs/52951947041)):

| | Start | Later |
|---|---|---|
| Core alone: taken by the heaps from the system | 14,432 KiB at 5 minutes | 14,952 KiB from minute 10 to 25, level |
| Core alone: of that, free | | about 2.6 MiB |
| Whole workload, 5,620 rounds: private memory, first and last half | 16,256 KiB | 15,940 KiB |
| Files open, threads | 187, 18 | 187, 18 |

**No rise in 30 minutes.** That said nothing about the four hours.

**Four and a half hours** (run [52971038681](https://github.com/rowan-smith/Sorite/actions/runs/52971038681), 97,381 rounds, optimised), private memory in MiB, middle value of each half hour, and the heaps at the end of each:

| Half hour | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 |
|---|---|---|---|---|---|---|---|---|---|
| Private memory | 18.4 | 18.6 | 18.7 | 18.8 | 19.4 | 18.9 | 19.2 | 19.0 | 19.3 |
| Taken by the heaps | 17.0 | 17.2 | 17.7 | 18.2 | 18.7 | 18.2 | 18.2 | 18.7 | 18.7 |
| of it free | 2.6 | 2.4 | 2.7 | 3.3 | 3.6 | 2.9 | 2.9 | 3.4 | 3.4 |
| the rest | 14.5 | 14.8 | 15.0 | 14.9 | 15.1 | 15.3 | 15.3 | 15.3 | 15.3 |

Files, threads and programs were the same early and late. Private memory rose by 0.9 MiB, less than in the two sessions of P4H-014 (1.7 and 2.8). What the heaps hold and do not call free rose by 0.8 MiB in three hours and then stayed level for an hour and a half. That is how caches and buffers that fill up behave, and not a leak of a fixed amount in each round. **It is not proof**: "the rest" includes blocks that Windows keeps ready for one size, and one session is not all sessions.

**In use or kept: not told apart.** That needs the blocks in use, and nothing lists them on the runners' Windows without new code in Sorite. `umdh` recorded 778 of some ten thousand blocks and no caller; then three commands of the debugger were tried in runs of 42 to 270 minutes ([52971038681](https://github.com/rowan-smith/Sorite/actions/runs/52971038681), [53014024099](https://github.com/rowan-smith/Sorite/actions/runs/53014024099), [53025807026](https://github.com/rowan-smith/Sorite/actions/runs/53025807026)), and each printed no block. The two shorter sessions, of 60 and 42 minutes, ended 0.7 and 0.2 MiB above their first half. What is left are Microsoft's event traces of the heap on a machine with its performance tools, or a build that counts its own allocations, which needs an exception for `unsafe` code. So: level for the last hour and a half, no sign of a leak in each round, **and still no proof of what the 0.9 MiB are**.

### Windows: the gap while a program starts paused {#p4h-019-gap}

A program that Sorite starts is paused, put into its job and then let go. If Sorite is killed before the job has it, the paused program stays for ever. **From the assignment on, the end of Sorite takes it along**, because the job ends its programs when its last handle closes, and only Sorite holds one.

In 300 starts on the CI runner a program was paused for 8.75 ms in the middle. Most of that time it is in its job already. **Outside its job it was for 14 µs in the middle, 36 µs in 95 of 100 and 64 µs at most** (run 52971038681; paused in all: 9.6, 10.9 and 13.0 ms). Only a kill, a crash or a power cut within these microseconds leaves a program behind.

| Way to close it | New system call | For and against |
|---|---|---|
| Leave it, with the clean end of P4H-014 | None | Only a kill or crash within the gap leaves one program behind, which has run nothing |
| Sorite puts itself into a job that ends with it | None | Works (`a_dying_parent_in_a_job_of_its_own_takes_the_paused_child_with_it`), but also ends what should outlive Sorite, such as a program the person detached. Not recommended |
| The job is named when the program is created (`PROC_THREAD_ATTRIBUTE_JOB_LIST`) | Yes: needs the owner's approval ([ADR 0064](../adr/0064-unsafe-rust-exception-policy.md)) | Closes the gap. Rust's own way to set it is not stable yet ([tracking issue](https://github.com/rust-lang/rust/issues/114854)) |

Recommended: leave it and look again when Rust's way is stable. **Nothing was changed.**

### Hours in the window, on all three systems {#p4h-019-hours}

The scripted session of [P4H-014](#p4h-014-long): large files, 36 files opened and closed in each round, a search, a terminal, another folder and back.

| System | Time | Rounds | Memory in MiB |
|---|---|---|---|
| **Linux**, VM, both corrections of the window, whole workload | 8 h 10 min | 1,907 | Private, middle value of each 250 rounds: 86.1, 85.0, 84.2, 83.6, 83.3, 77.4, 77.3, 77.2 |
| **macOS**, CI runner, run [52971038681](https://github.com/rowan-smith/Sorite/actions/runs/52971038681) | 4 h 30 min | 944 | What the system counts for the process, each half hour: 180, 199, 188, 172, 176, 213, 174, 198, 193 |
| **macOS**, a second time, run [52980001351](https://github.com/rowan-smith/Sorite/actions/runs/52980001351) | 4 h 30 min | 947 | 185, 182, 197, 189, 172, 188, 172, 170, 172 |
| **Windows**, CI runner, run [52980001351](https://github.com/rowan-smith/Sorite/actions/runs/52980001351) | 4 h 31 min | 183 | Private, each half hour: 338, 402, 411, 409, 416, 419, 421, 421, 420 |

- **No session ended with an error**. Files, threads and programs were the same early and late, but for one thread more on Windows.
- **On Linux memory fell**, by 9 MiB, where it had risen by 3.4 MiB with one of the two corrections. 6 MiB of that went at once after 5.2 hours; what was given back then was not looked into. Work took no longer at the end than at the start. The program is the code of 2026-12-31, 10:44 UTC, before the four corrections above. Builds and other measurements ran on the machine for the first seven and a half hours.
- **On macOS it goes up and down by 40 MiB without a direction.** That count also takes in memory that the system shares with the graphics side, so it cannot be compared with the figures of Linux.
- **On Windows it rose by 18 MiB from the second half hour on and was level in the last three.** It moves between two levels: most rounds end at 411 to 424 MiB, some at 341 to 352, and the lower one hardly rose. What the difference is and what rose was not looked into; that is still open. Windows draws in software there, inside the program, which took nearly three of the four processors the whole time, so a round took 89 seconds and not 15 to 17, and there were only 183. The figures say little about Windows with a graphics card.
- A CI job ends after six hours, so Windows and macOS have no eight-hour session. **None ran on a physical machine**, with a real screen, a graphics card, sleep or a second screen: [FINAL-000](../testing/remaining-verification.md).

This is what one workload held for these hours. It is not a claim that memory never grows, nor that every system is reliable in full.

### The index confirms files together {#p4h-019-confirm}

In extended run [52971181795](https://github.com/rowan-smith/Sorite/actions/runs/52971181795) two indexing tests ran out of time on Windows: `a_killed_session_resumes_without_redoing_committed_work` and `a_reindex_that_a_shutdown_cuts_off_goes_on_in_the_next_session`. Both waited 30 s for 300 small files. **A fault of Sorite, not of the tests**; their limits stay.

A file that was read within two seconds of its last change is looked at once more when that time has passed. The result was written for each file on its own, and every write waits for the disk. Both tests had stopped, by the state they printed, inside one such batch of about 300 files. That fits 0.1 s for each write on a runner whose disk was busy. The same happens to a person after a checkout or a build that writes many files.

Now one write holds a whole batch. `files_read_right_after_a_change_are_confirmed_together` counts them: 300 before, 1 now, and nothing is left to confirm in the next session.

**Left as it is:** a file that goes away still takes two to four writes, in an order that a crash cannot spoil. Removing a folder of thousands of files from the index is slow on such a disk. It happens in the background.

### CI since P4H-016 {#p4h-019-ci}

| Run | Commit | Result |
|---|---|---|
| [52945445748](https://github.com/rowan-smith/Sorite/actions/runs/52945445748), extended | `eeb380fd` | Passed on Linux, Windows and macOS, the window against WSL included. Covers P4H-015 and P4H-016 |
| [52951768060](https://github.com/rowan-smith/Sorite/actions/runs/52951768060) | `bec3772a` | Only the [approval race](#p4h-019-race) failed |
| [52952346526](https://github.com/rowan-smith/Sorite/actions/runs/52952346526) | `c91e00f6` | Passed |
| [52971021617](https://github.com/rowan-smith/Sorite/actions/runs/52971021617) | `0222010b` | Passed, with the four corrections |
| [52971181795](https://github.com/rowan-smith/Sorite/actions/runs/52971181795), extended | `0222010b` | **Failed.** Windows: [two indexing tests](#p4h-019-confirm). Linux: every test passed, then the disk was full before the checks of the product build, which did not run. The job now makes room there |
| [52987637020](https://github.com/rowan-smith/Sorite/actions/runs/52987637020) | `53e90d4e` | Only the frozen [WebView's memory](#p4h-019-webview) failed |
| [52987672888](https://github.com/rowan-smith/Sorite/actions/runs/52987672888), extended | `53e90d4e` | One test failed [on each system](#p4h-019-once); the rest passed on Linux, Windows and macOS |
| [53007797050](https://github.com/rowan-smith/Sorite/actions/runs/53007797050) | `79032cef` | Passed |
| [53007830662](https://github.com/rowan-smith/Sorite/actions/runs/53007830662), extended | `79032cef` | Rust passed on Linux and Windows, with the tests that had failed there, and the frozen WebView on all three. **Failed:** [a container's end](#p4h-019-once). macOS: the Rust job got no machine and tested nothing. The Windows archive was built and starts; its job reached its hour before the last measurement |
| [53007990479](https://github.com/rowan-smith/Sorite/actions/runs/53007990479), repeats | `79032cef` | Windows and Linux: no failure in 100, 60 and 200 repeats, except [the coverage test](#p4h-019-once), 1 of 300. macOS: no failure in 100 and 60 repeats, and [the monitor of processes](#p4h-019-terminal) 3 of 100 |
| [53014025466](https://github.com/rowan-smith/Sorite/actions/runs/53014025466) | `7a23fe33` | Passed, with the container's end corrected |
| [53028555923](https://github.com/rowan-smith/Sorite/actions/runs/53028555923), extended | `0170a594`, **the last code of the product in this phase** | **Every test passed on Linux, Windows and macOS**, with real tools, language servers and Docker's engine. The archives for Linux, Windows and both kinds of Mac were built and start. The job for the native one on Windows passed every step and then reached its hour while it stored its cache, so GitHub shows it as cancelled. |
| [53025809414](https://github.com/rowan-smith/Sorite/actions/runs/53025809414) | `142d6f4b` | Passed |
| [53028528095](https://github.com/rowan-smith/Sorite/actions/runs/53028528095) | `0170a594` | Passed |
| [53030678005](https://github.com/rowan-smith/Sorite/actions/runs/53030678005) and [53036405762](https://github.com/rowan-smith/Sorite/actions/runs/53036405762), repeats | `a5a707e9`, `6790a072`: only tests and CI differ from `0170a594` | The coverage test: no failure in 300. Windows: none in 200. macOS: [the monitor of processes](#p4h-019-terminal) 1 of 100 in each. The first was cancelled once its repeats had ended |
| [53030680042](https://github.com/rowan-smith/Sorite/actions/runs/53030680042) | `a5a707e9` | Passed |
| [53036406611](https://github.com/rowan-smith/Sorite/actions/runs/53036406611) | `6790a072` | Did not run: cancelled while it waited, when the next commit came. That one holds its changes |
| [53038813943](https://github.com/rowan-smith/Sorite/actions/runs/53038813943) | `8e8d524f`, with this report | Passed |

### Tests that failed once, since then {#p4h-019-once}

Extended run [52987672888](https://github.com/rowan-smith/Sorite/actions/runs/52987672888) on `53e90d4e` had one failure on each system. The two indexing tests of [before](#p4h-019-confirm) passed on Windows.

| Test | Where | Result |
|---|---|---|
| `coverage_runs_and_verifies_an_applied_proposal` | Linux | **A fault of Sorite**, corrected: see below |
| `child_trees_are_attributed_with_macos_measures` | macOS | **Not the monitor: the terminal's shell had ended.** Why is [open](#p4h-019-terminal) |
| `a_child_resumed_before_its_resume_is_stopped_as_a_possible_bypass` | Windows | The job's list still named the program right after it was ended. **Not explained, not seen again**: in 200 repeats it was gone at the first look, after about 10 µs. The test now looks for up to three seconds and says how long it took |
| `a_coverage_run_reports_tests_and_marks_lines` | Linux VM, once in a full check; again in the first of 300 repeats in CI (run [53007990479](https://github.com/rowan-smith/Sorite/actions/runs/53007990479)) | **A small fault of Sorite**, corrected: see below. It had not been seen in 4,500 passes in between. What the test prints since then showed it: the coverage was ready and its tests still counted as running |
| `a_project_that_is_put_back_leaves_the_program_in_doubt_beside_a_new_tool_folder` | Linux VM, once in a full check | **A fault of the test.** It moves the project away and back while its build waits, but Cargo could still be compiling the macro in it and then found no folder. *Reproduced* with a slow macro and a longer absence. The test now waits for the macro too, and passes with both |
| `a_container_is_operated_and_the_engine_agrees` | Linux, extended run [53007830662](https://github.com/rowan-smith/Sorite/actions/runs/53007830662) on `79032cef` | **A fault of Sorite**, corrected: see below |

**An agent's tests could start before the proposal's files were there.** Text of an applied proposal changes at once. Files that it adds, moves or removes are changed in the background, and an agent could start its tests or its build meanwhile. They ran the code from before. Sorite saw that and rightly said that the run verified nothing, but it was wasted and its result misleading. *Reproduced* here in 7 of 162 passes with six at a time. Such a start is now refused, with "ask again in a moment", until the files are in place: 0 of 158. Tests: the same one, which now tries too early on purpose, and `a_build_does_not_start_before_the_applied_files_are_in_place`.

**"Failed", although the container had ended.** After an action Sorite reads what became of the container and does not trust how the command ended. It read the engine's list, which follows a moment later. *Reproduced* with Docker 29: right after `kill` the list still said "running" in 51 of 60 tries, for about 6 ms; the container's own state was right each time. Starting the `docker` program usually takes longer than that, on the busy runner it did not, and Sorite said "Docker said:" with nothing after it. What the list shows as not done is now asked of the container itself, and a failure without words from Docker says that it is not done. The tree was not affected: read right after the engine's own event, the list was right 80 of 80 times. Tests: the same one, 9 passes against a real engine, and `an_action_reports_what_the_engine_shows_afterwards` with a list that is behind.

**A coverage result could be ready before its tests.** Tests and coverage are taken up one after the other when a run ends. When it ended exactly between the two, and the report was read within microseconds, the coverage was ready while its tests were shown as running until the next update. Agents wait for both and saw nothing of it. *Reproduced* with a pause of 15 and one of 5 ms at these two places: 40 of 40 passes failed. With the same pauses and the correction, 40 of 40 passed. The coverage now waits until its tests are taken. The test is the same one, unchanged.

### The WebView's 166 MiB: not collected yet {#p4h-019-webview}

In push run [52987637020](https://github.com/rowan-smith/Sorite/actions/runs/52987637020) the frozen WebView on Linux again grew by more than its limit of 80 MiB after 20 large files: by 157 MiB. This time the check could say why. Made to collect, the engine kept **4 MiB** of them, and all 20 editor views were gone. Nothing holds the closed files: WebKit had not cleaned up within the 30 seconds that the check waits.

The limit, the wait and the frozen WebView are unchanged, so the check can fail like this again. Judging it by the figure after the collection would test what it is meant to find, files that are held, without this chance. That changes what the check accepts, so it is left to the owner.

### Sorite through its own CLI {#p4h-019-cli}

Session 50, to answer a question left by the [Linux work](#p4h-019-glibc): what does a person on RHEL 9 see when the preview host lacks its library? Seven calls, half a second of waiting in all, 17 KiB of answers.

| Call | Took | Use |
|---|---|---|
| `project_info` with `summary` | 48 ms | Listed every language server as `inactive`. None was started for the whole session |
| `search_text` for the program's name in 3,300 files | 347 ms | Led to the file. Said that it stopped at 32 MiB, before which file, and that six files were too large |
| `indexed_symbols` | 50 ms | Right place at once, although the index was still being built, which it said |
| `search_text` in one folder | 47 ms | Led to the two places that show the end of a host |
| `read_range`, twice | 18 and 33 ms | Showed the reason |

**It found a defect:** the tab would say "the preview host crashed (exit code 127)". It now names the missing library and what previews need. Test: `a_host_whose_libraries_are_missing_says_which`, with the system's own message from AlmaLinux 9. The tab itself was not looked at there.

One call was refused, for a field `regex` that the tool does not have; the answer named the fields it has. One tool was asked for under a wrong name. **What was missed:** a list of the declarations of one file. The descriptions named one, `outline`, that agents were not offered; [corrected](#p4h-019-cheap). No saving is claimed.

### A terminal whose shell ends at once, on macOS {#p4h-019-terminal}

**Open.** `child_trees_are_attributed_with_macos_measures` failed in 5 of 300 repeats on CI's macOS ([53007990479](https://github.com/rowan-smith/Sorite/actions/runs/53007990479), [53030678005](https://github.com/rowan-smith/Sorite/actions/runs/53030678005), [53036405762](https://github.com/rowan-smith/Sorite/actions/runs/53036405762)). It waits for a sample that holds a task and a terminal. The monitor was right to leave the terminal out: `/bin/bash` had ended, with code 1 and an empty screen, and Sorite had not stopped it. A person would see a new terminal that is over at once, and would have to open another.

| Asked | Answer |
|---|---|
| Does it come from other terminals that end beside it? macOS takes a terminal away from everybody when its session ends, and its number is used again | **Not seen.** 2,000 programs that wait in a new terminal, with three others opening and ending beside them all the time: none ended early on macOS, none on Linux, whether the old terminal was closed before or after its program had ended. It used `/bin/sh` and no other part of the core |
| Did the shell leave by itself, or did a signal end it? | **Not known.** The library for terminals gives code 1 for a signal too and names the signal apart. Sorite does not keep that name, nor an error while waiting for the program |
| On Linux or Windows? | Not seen |

**2027-01-01:** the signal and a failed wait are now reported, and a likely cause is corrected: [below](#p4h-017-terminal).

## P4H-017: the whole phase, measured {#p4h-017}

### In short {#p4h-017-summary}

Phase 4H made Sorite **smaller, quicker and safer to leave running**, without taking a feature away. Against the code that Phase 4 was accepted with, on one machine:

- **Memory**: 13 to 26 % less in the window. One file 140 MiB (161), a folder 147 (200), 50 files 178 (221). The aim of less than 150 MiB when idle is met on this machine.
- **Speed**: a start with nothing in memory 183 ms (240), a key in a very long line 7 ms (15), 200,000 lines in the terminal 172 ms (225), searching for text during the first index 129 ms (183).
- **What got worse**: the first index of a large project takes two to three times as long, because it now also builds the search index. Colours in a file of 900 KB come 0.4 ms later. The core alone needs 5 to 13 MiB more with a small project.
- **Against EM-006**, about half of the memory that grew since then is taken back ([table](#p4h-017-em016)).
- **Safety**: measuring led to more than ten defects in data, permissions and cleaning up, all [corrected](#p4h-017-correctness).

Every figure comes from one virtual machine without a graphics card, or from CI runners. None was taken on a physical machine, and none says anything about agents working faster.

### Before and after {#p4h-017-compare}

The code of the owner's acceptance of Phase 4 (`a42dcda8`, the product as in `d2f7ee80`) against `53e90d4e`, after which this phase only corrected when an agent's tests may start and what is said about a container, release builds, on the VM of [P4H-001](#p4h-001-conditions), in turns. Middle values of five rounds; *n of 5* says in how many rounds today's build was on that side. A Linux window session of hours ran beside both and took half a processor. What looked slower was repeated later on a quiet machine. Raw data: `data/phase-4h-017-compare.json`, `-quiet.json`, `-quiet-core.json`.

| Memory, whole program, in MiB | Before | Now | |
|---|---|---|---|
| One small file, idle | 161 | **140** | 5 of 5 |
| A folder open, idle | 200 | **147** | 5 of 5 |
| 50 files open | 221 | **178** | 5 of 5 |
| After going through a 900 KB file | 238 | **193** | 5 of 5 |
| After 200,000 lines in the terminal | 215 | **176** | 5 of 5 |
| Apache Arrow, core alone, idle | 137 | **89** | 5 of 5 |
| Sorite's own source, core alone, idle | 109 | **85** | 5 of 5 |
| Core with a few files | 45 | 49 | higher in 5 of 5 |

| Time | Before | Now | |
|---|---|---|---|
| Start until usable, warm | 115 ms | 108 ms | 4 of 5 |
| Interface work for a key, 100 KB file | 1.43 ms | **1.24 ms** | 5 of 5 |
| A key in a line of 1 MB | 14.6 ms | **6.8 ms** | 5 of 5 |
| Go to the end of that line | 15.5 ms | **11.2 ms** | 5 of 5 |
| 200,000 lines in the terminal | 225 ms | **172 ms** | 5 of 5 |
| New session and folder, core | 6.4 ms | **4.8 ms** | 3 of 5; a second time 6.8 and 4.8, 5 of 5 |
| Open a 900 KB file | 44 ms | 38 ms | 4 of 5 |
| Choose another open file | 8.1 ms | 8.0 ms | the same |
| Open one of 50 files | 17.2 ms | 18.4 ms | slower in 4 of 5, see below |
| Colours after a key in 900 KB, on a worker | 5.7 ms | 8.0 ms | slower in 5 of 5, see below |
| A key in 900 KB, main thread | 0.046 ms | 0.055 ms | slower in 5 of 5, see below |

| A project for the first time, core alone | Before | Now | |
|---|---|---|---|
| Arrow: text search while its index is built | 183 ms | **129 ms** | 4 of 5 |
| Arrow: the first file, meanwhile | 87 ms | **48 ms** | 4 of 5 |
| Sorite's source: find the projects | 21 ms | **16 ms** | 5 of 5 |
| Arrow: until everything is indexed | 6.1 s | 15.1 s | **slower in 5 of 5** |
| of it processor time | 9.0 s | 17.2 s | **more in 5 of 5** |
| Sorite's source: until everything is indexed | 3.0 s | 10.1 s | **slower in 5 of 5** |

**What is worse, and why:**

- **The first index** takes two to three times as long, because the search index is built too. The owner approved that on 2026-12-31 for searches that take a quarter to a half of the time ([below](#p4h-017-index)). It happens once for a folder and gives way to typing.
- **Colours after a key in a file of 900 KB** take longer on a worker: 2.3 ms beside the other program, **0.4 ms on a quiet machine** (3.5 and 3.9, 4 of 5). That is the price of jemalloc which [P4H-006](#p4h-006-integrated) and [P4H-009](#p4h-009-jemalloc) saw and could not tune away. No key and no frame waits for it.
- **Opening one of 50 files and a key in 900 KB are not slower after all.** Repeated on a quiet machine they took 14.9 and 14.6 ms, and 0.031 and 0.032 ms. A few steps of one or two milliseconds in conversations, panels and notifications went the same way: they came from what ran beside them.
- **The core with a few files** holds 4 MiB more, with its caches for a folder. In the window the smaller program outweighs that.

### Against EM-006, where EM-016 began to count {#p4h-017-em016}

[EM-016](extension-management-validation.md) recorded what grew since EM-006 (`1f90c9d7`). The same three programs in turns, five rounds, middle values. Raw data: `data/phase-4h-017-em006.json`; the actions on extensions, version control and folders are the middle of three runs of `sorite-perf --extension-baseline`.

| Measure | EM-006 | Phase 4 accepted | Now | What became of the rise |
|---|---|---|---|---|
| Idle, one file, MiB | 118 | 161 | **140** | 21 of the 43 MiB taken back |
| of it pages of the program | 31.2 | 61.7 | **40.2** | 21.5 of 30.5 taken back, by the smaller program ([P4H-012](#p4h-012)) |
| of it heap | 32.9 | 45.2 | 42.2 | 3 of 12.3 taken back |
| Interface work for a key, ms | 0.57 | 1.65 | 1.38 | a quarter taken back; what remains draws the parts that EM-006 did not have |
| Processor for a frame while typing, ms | 1.9 | 3.1 | 2.7 | as above |
| First frame shown, ms | 98 | 124 | 112 | about half taken back |
| New session and folder in the core, ms | 3.0 | 6.8 | **4.8** | about half taken back |
| First version control action, ms | 1.9 | 3.1 | 2.5 | half taken back |
| Turn an extension off, ms | 0.8 | 2.1 | 1.8 | a quarter taken back |
| Switch to another folder, main thread of the core, ms | 0.02 | 0.33 | 0.39 | **not taken back**. In the window a switch takes 13 ms, as before the phase |
| Core with a folder, MiB | 19.6 | 36.1 | 41.4 | **not taken back**: 5 more, for caches and jemalloc |
| A key in 100 KB, main thread, ms | 0.026 | 0.033 | 0.037 | **not taken back**; far below a frame |
| Choose an open file, core, ms | 0.040 | 0.038 | 0.039 | none |
| Agents: list files, search without a match, ms | 1.2, 22.6 | 1.3, 22.7 | 1.2, 21.8 | none |

The product still needs more than at EM-006 in every row on memory. It also does more: this phase does not claim that all of the rise is explained function by function.

### The unified interface over time {#p4h-017-ui}

The first build of the unified interface (UI-001, `9f4bff65`), the acceptance of Phase 4 and today, in turns, three rounds, middle values. That first build cannot run the terminal workload. Raw data: `data/phase-4h-017-ui001.json`.

| Measure | UI-001 | Phase 4 accepted | Now |
|---|---|---|---|
| Open one of 50 files, ms | 16.9 | 17.8 | 17.0 |
| Choose another tab, ms | 6.8 | 8.8 | 7.8 |
| Open a 900 KB file, ms | 45 | 57 | 50 |
| A page further in it, ms | 8.4 | 9.3 | 9.0 |
| Open a file of 10 MB, ms | 54 | 59 | **47** |
| A key in a line of 1 MB, ms | 18.1 | 18.8 | **8.6** |
| Split the editor, ms | 16.2 | 8.9 | 9.2 |
| Type with two views of a file, ms | 17.7 | 12.5 | 12.3 |
| Show a view beside the editor, ms | 9.7 | 6.2 | 6.7 |
| Search in the window, ms | 21.7 | 20.0 | 20.0 |
| 50 files open, MiB | 149 | 220 | 179 |
| Two views of a file, MiB | 170 | 237 | 195 |

Choosing a tab and opening a file of 900 KB are still 1 to 5 ms behind the first build. Three rounds beside another program separate differences of about 2 ms badly, so these two are likely, not certain. Memory is 25 to 30 MiB above it.

Two more points that EM-016 asked about: **a file is no longer parsed twice** by the editor and the index ([P4H-009](#p4h-009-syntax)), and **freed memory no longer stays with the program**: after a second it goes back to the system ([P4H-006](#p4h-006-integrated)).

### Windows, tabs, conversations and other views {#p4h-017-views}

The same two programs, three rounds, middle values. Raw data: `data/phase-4h-017-views.json`.

| Measure | Before | Now |
|---|---|---|
| Start with nothing of the program in memory, until usable | 240 ms | **183 ms** |
| Two windows, MiB | 262 | **227** |
| A 900 KB file opened and closed 30 times, end, MiB | 205 | **163** |
| A minified script of one line, a key | 16.3 ms | **6.0 ms** |
| A minified JSON file of one line, a key | 18.4 ms | **7.9 ms** |
| A file of 50 MB, to its end | 11.7 ms | **7.7 ms** |
| AI workbench with 10,000 messages, end, MiB | 212 | **167** |
| Diagnostics after opening a file | 78 ms | 66 ms |
| 250, 500 and 1,000 tabs: choose one | not measured in these rounds | 7.9, 10.0 and 11.2 ms |
| 250, 500 and 1,000 tabs, MiB | 586 for 1,000 ([before P4H-007](#p4h-007-measured)) | 201, 214 and 238 |
| The project tree with 5,000 files: jump, all folders open | no such workload | 5.8, 18.5 ms |
| Search Everywhere: open, a letter | no such workload | 16.8, 10.6 ms |
| Change the theme | no such workload | 13.3 ms |

**Memory right after a very large file is higher now, and lower two seconds later.** The workload with files of 20 and 50 MB ends at once after the last one and shows 359 MiB, before 287; the largest set of core actions 181 and 110. The same file of 50 MB opened alone, whole program: 303 MiB after one second (before 216), **200 after two** (before 213), 198 after 15 (before 214). jemalloc keeps what was freed for up to a second, which is its [approved setting](../adr/0119-jemalloc-on-linux.md). Nothing is lost, but the peak is real.

### Projects and language servers {#p4h-017-projects}

The core alone, before and after, three rounds, middle values. Raw data: `data/phase-4h-017-projects.json`.

| Search for text, warm | Before | Now |
|---|---|---|
| commons-lang (Java) | 57 ms | **37 ms** |
| nlohmann/json (C++) | 69 ms | **49 ms** |
| express (JavaScript) | 14 ms | **9 ms** |
| ripgrep (Rust), flask (Python) | 13, 11 ms | 20, 12 ms: spread too wide to tell |
| Newtonsoft.Json (.NET) | 46 ms | 56 ms, **slower in 3 of 3** |

| Memory of the core, idle, MiB | Before | Now |
|---|---|---|
| Newtonsoft.Json | 86 | **67** |
| commons-lang | 81 | **64** |
| nlohmann/json | 92 | **75** |
| express, small | 48 | 53 |
| One file each of five languages with their servers, whole tree | 1,034 | 1,015 |

- **Small projects need 5 to 13 MiB more, large ones 16 to 25 less.** jemalloc and the search index have a fixed cost, and give back more after work.
- **rust-analyzer needs what it did** (989 and 1,019 MiB on ripgrep). Less is only to be had by asking less of it ([P4H-010](#p4h-010-rust)). **pyright takes 264 MiB, before 220**, in every round. Likely because Sorite now waits until it has read the whole project; that was not shown.
- **A server counts as ready later than before**: rust-analyzer after 3.8 s and not 3.0, pyright after 1.7 s and not 0.2. Since [P4H-004](#p4h-004) Sorite says so when the answers are complete, not when the server first replies. It is no slower for it.
- **The pages of agents and skills hold nothing once closed**: with as many files as are allowed, 57 MiB with the page open and after opening it 20 times (before: 83).
- **Git**: who changed each line of a file with 1,000 changes takes 612 ms (before: 627); references by name in that project 8 ms (before: 25).
- Not run: the large .NET solution, whose source is not on this machine.

### The search index {#p4h-017-index}

On by default since the owner's decision of 2026-12-31, which asked for these figures. Release build, no window, sessions with and without it in turns.

| | Apache Arrow | Sorite's own source | axum |
|---|---|---|---|
| Files, source | 5,408, 64 MiB | 2,321, 37 MiB | 511, 2 MiB |
| **Built cold**: until all indexes are done | 14 s (without it 4) | 9 s (2) | 1.2 s (0.3) |
| Processor time for it | 17 s (8) | 9 s (3) | 1.1 s (0.3) |
| On disk, all indexes | 104 MiB (21) | 78 MiB (16), 41 from the next session on | 6.5 MiB (1.8) |
| **Searched warm**: a word that is nowhere | 61 ms (255) | 30 ms (114) | 5 ms (19) |
| A common word, such as `TODO` | 102 ms (255) | 36 ms (111) | 7 ms (19) |
| Longest turn of the main thread meanwhile | 1.2 ms (1.1) | 0.9 ms (0.2) | 0.2 ms (0.2) |
| A letter typed while there is work to index, longest | 0.10 ms (0.07) | 0.06 ms (0.07) | 0.05 ms (0.06) |

In brackets: the same without the index. **Searches take a quarter to a half of the time**, building takes about seven to ten seconds more in the two larger projects, once, and the editor answers as before: while somebody types, indexing waits. It needs one and a half to three times the size of the source on disk. The settings show the size, give space back, and turn it off everywhere or for one workspace.

### Sorite's own answers and a language server's {#p4h-017-matched}

The same questions about 23 declarations chosen at random in each of two projects, answered by Sorite's index, by its text search and by rust-analyzer, and held against **the compiler**: in a copy, one declaration is marked as deprecated, and rustc then names every use of it. [`matched_answers.py`](https://github.com/rowan-smith/Sorite/blob/main/tools/perf/matched_answers.py), development build, VM of [P4H-001](#p4h-001-conditions).

| | ripgrep | axum |
|---|---|---|
| **Where is it declared?** Symbol index, no server | 23 of 23, 24 ms | 23 of 23, 25 ms |
| **Where is it used?** rust-analyzer | 165 of 165, nothing wrong, 112 ms | 295 of 301, 264 ms |
| of which first: until the server was ready | 7.7 s | 17.0 s |
| **Where is it used?** By text, no server | 110 of 165, 896 other lines, 34 ms | 123 of 301, 530 other lines, 36 ms |
| Text answers that said they were cut short | 4 of 23 | 4 of 23 |

- **For where something is declared, the index is enough**: as right as the server, and there before it has started.
- **For where something is used, text is no substitute.** Most of the other lines are other things of the same name; what is missing was cut off at the limit of the answer, which says so.
- **rust-analyzer missed 6 uses in axum** although it was ready: 5 of `Body` (one in a macro, four in tests) and one method in a test. It also gave 59 lines with `Self`, which are right and which the compiler does not name, and 8 uses inside other macros, which the compiler leaves out. So "ready" is not "complete". Sorite's answer called itself authoritative without a reservation; it now names what can be missing.

It is one language and two projects of moderate size. It says nothing about C#, for which [ADR 0108](../adr/0108-dotnet-intelligence-architecture.md) has its own comparison, nor about agents doing better work.

### The agentic workbench {#p4h-017-workbench}

The [measurement plan](./agentic-workbench-assessment.md#5-measurement-plan-advisory) with [AW-013's results](./agentic-workbench-validation.md#aw-013) of 2026-12-24. "Now" is measured again in this assessment; what is not was not repeated.

| Scenario | AW-013 | Now |
|---|---|---|
| Start with AI off, on, and with 20 tabs to restore | 100, 100, 100 ms | |
| First use | 6.7 ms | 6.6 ms |
| Open a conversation of 300 and of 10,000 messages | 11.2, 8.8 ms | 10.2, 8.1 ms |
| A step of scrolling in them | 6.0, 6.0 ms | 5.7, 5.8 ms |
| Typing in a file, and while a message is kept with each key | 5.8, 6.2 ms | 5.7, 5.8 ms |
| Memory with the conversations open, MiB | 226 | **168** |
| Turn AI off with runs and conversations open | 2.9 ms | 3.1 ms |
| Core memory with 10,300 messages, MiB | 42 | 61, with the search index |
| Core memory after AI was turned off and on ten times, MiB | 42 | 49, before the phase 55 |
| Requests to the network when 20 tabs come back | 0 | |

Times of the window and its memory are five rounds on a quiet machine, in turns with the code before the phase, which differs by less than its spread in every step (raw data: `data/phase-4h-017-quiet.json`). Agents without a paid model were measured as [synthetic runs](./agentic-workbench-validation.md#aw-013) only. What a real agent gains from Sorite is [P4H-018](#p4h-018), prepared and not run.

### Several views and profilers {#p4h-017-tools}

What a tool that Sorite starts adds to the program it watches, five runs of a small program that computes and allocates, middle values:

| Tool | Program alone | Watched |
|---|---|---|
| Node.js, processor and memory profile | 0.66 s | 0.72 and 0.75 s |
| Java, flight recording with the `profile` settings | 2.5 s, 4.0 s of processor | 2.7 s, 4.6 s |
| Python, memory with memray | 0.50 s | 0.75 s |

The other profilers were not measured. A program that allocates more, or runs longer, pays differently.

### What was adopted {#p4h-017-adopted}

Each was measured on its own, in turns with the build before it. The figures are in the package's own section.

| Package | Change | Before | After |
|---|---|---|---|
| [004](#p4h-004-start) | Fonts, extensions and settings read once, beside the window | 123 ms until usable | 109 ms |
| [006](#p4h-006-integrated) | jemalloc on Linux, freed memory goes back after a second | 224 MiB, Arrow idle | 195 MiB |
| [007](#p4h-007-measured) | Syntax trees nobody uses are dropped; tabs out of sight are not drawn | 586 MiB with 1,000 tabs | 261 MiB |
| [009](#p4h-009-syntax) | A text is parsed once for editor, index and symbol search | 225 ms a letter beside a large unsaved file | 2.7 ms |
| [009](#p4h-009-watcher) | Changed files are not compared with every open one | 1.7 s of the main thread for 5,000 changes | 18 ms |
| [009](#p4h-009-text-index) | Search index, on by default since the owner's decision | 325 ms for an absent word in 5,408 files | 79 ms |
| [009](#p4h-009-searches) | Searches by a language server have no deadline | Roslyn: 20 to 26 s, asked again | 14 to 16 s, one search |
| [010](#p4h-010-builds) | Builds give way to the editor | rust-analyzer ready after 58 s beside four builds | 24 s |
| [011](#p4h-011-index) | 4 MiB of index pages in place of 16 | 53 to 62 MiB in the core | 42 to 45 MiB |
| [012](#p4h-012-fixed) | No debug information in the program; used code lies together | 433 MB; 169 MiB with one file | 102 MB; 136 MiB |
| [016](#p4h-016-longline) | A long line is not read from its start for each key | 14.1 ms a key in a line of 1 MB | 6.7 ms |
| [019](#p4h-019-search) | Agents' search leaves files that are no text after 8 KiB | Stopped at 5,000 files with the index | Complete |

### What was tried and not adopted {#p4h-017-rejected}

| Tried | Why not |
|---|---|
| [One or four areas of the C library's allocator, fixed limits](#p4h-006-compared) | One: 20 s of processor time to index Arrow, not 8. Four: 17 ms more at the start. Limits: 1 ms a frame |
| [mimalloc](#p4h-006-compared) | Better in the terminal, worse with 50 files than jemalloc |
| [Other jemalloc settings for parsing](#p4h-009-jemalloc) | None made a difference that could be told from chance |
| [Trees dropped by the machine's free memory](#p4h-007-trees) | The same result as a fixed limit |
| [The preview engine without its graphics library](#p4h-008-rejected) | 50 ms faster, but one start in eight waits half a second, and a page could end its host |
| [One index worker while a server loads](#p4h-009-server-start) | The index took a quarter longer, the server was no sooner ready |
| [Other rust-analyzer settings](#p4h-010-rust) | Only one saves memory, and the first whole search takes it back |
| [Smaller code for crates that are not hot](#p4h-012-measured), equal functions joined, a build without AI | 3 % smaller for 2.6 % slower typing; 104 bytes; a second product to test |
| [Binary transport for large files](#p4h-005) | For the frozen WebView build only; superseded by the owner |
| [Another way of drawing](#p4h-016-options) | No measured limit asks for it |

### Correctness and data {#p4h-017-correctness}

Measuring and reading led to defects that had nothing to do with speed. The serious ones:

- **A prepared repository could start a program while Git only read it**, without permission ([013](#p4h-013-fixed)).
- **An AI key could reach every task and debugged program** when its variable had an unusual name; **the text of a key file could be put together from the search index** ([013](#p4h-013-fixed)).
- **A damaged list of credentials or extensions** lost access to passwords, or could have given one extension the permissions of another ([014](#p4h-014-stores)).
- **After 10,000 steps of undo a file that was never saved counted as saved** ([011](#p4h-011-fixed)).
- **Renames** that missed files in a second C++ project or changed the wrong name in Java are refused or right ([004](#p4h-004-second), [008](#p4h-008-choices)).
- **Windows: closing Sorite while a program was starting** left that program paused for ever ([014](#p4h-014-paused)).
- **An index that never got done** after more than 32 MiB in one folder ([009](#p4h-009-reindex)), and a watcher that saw nothing while one file was written all the time ([009](#p4h-009-watcher)).
- **Two small leaks** of the window, for each opened file ([014](#p4h-014-long)).
- **An agent's build** whose settings changed while it was being started began before it was stopped, and its tests could read as passed ([019](#p4h-019-race)).
- **An agent's tests could run on the code from before**, while the files of an applied proposal were still being put in place ([019](#p4h-019-once)).
- **An action on a container was reported as failed** although it had worked, when Docker's list was a moment behind ([019](#p4h-019-once)).

No feature was removed. No unsafe code was added in this phase beyond [ADR 0064](../adr/0064-unsafe-rust-exception-policy.md)'s register, except the approved allocator on Linux ([ADR 0119](../adr/0119-jemalloc-on-linux.md)).

### Sorite through its own CLI {#p4h-017-cli}

Session 51, for a question that P4H-011 left: does the resource monitor cost more when several views show it? 12 calls, 1 refused, 1.3 s of waiting in all, no language server started.

- `outline` of the file (109 ms) led to the two methods that say who is watching, and `read_range` showed them: **the Resources view and the memory of extensions share one sampler**, which runs while at least one is shown. So a second view adds what it takes to draw it, and no second look at the processes. This replaces the measurement that was planned.
- `search_text` for the method (300 ms) named its one caller outside the tests.
- **Not helpful:** the first two questions to the symbol index came before it had read that file. It said so both times, and the third answer was right. A folder that was guessed was refused, because it is a file.
- The new wording about what is missing and why was enough to choose the next question. No saving is claimed.

### Functions, safety and accessibility {#p4h-017-checks}

| What | Evidence |
|---|---|
| Functions, all systems | **Every test passed on Linux, Windows and macOS** on the last code, `0170a594` ([53028555923](https://github.com/rowan-smith/Sorite/actions/runs/53028555923)) |
| Real tools and language servers | The slices of the same run: Rust, C and C++, Java, JavaScript, Python, .NET, tests with coverage, profiling, packages, Docker's own engine |
| Safety | In every run: the check of `unsafe` code against [the register](../adr/0064-unsafe-rust-exception-policy.md), licences and known faults of dependencies, containment of agents' programs with the kernel's limits, hostile extensions and pages. Reviewed by reading in [P4H-013](#p4h-013); damaged files and fuzzing in [P4H-014](#p4h-014) |
| Accessibility | The tree that screen readers get, contrast and use by keyboard are tested in every run on all systems. **No screen reader and no input method was used by a person** ([FINAL-000](../testing/remaining-verification.md)) |
| Long sessions | [P4H-019](#p4h-019-hours) |
| No feature removed | The [inventory of the interface](unified-ui-inventory.md) lists every command, view and setting, and a test fails when one is not in it. The inventory is kept by hand: it shows that nothing is gone, not that each one works. The snapshots of the window are compared in every run |
| Archives of this state, unsigned | [53028555923](https://github.com/rowan-smith/Sorite/actions/runs/53028555923): native for Linux, Windows and both kinds of Mac, and the frozen WebView. GitHub keeps them for 14 days; nothing is published |

### What stays open {#p4h-017-limits}

| Limit | Where it goes |
|---|---|
| **No figure comes from a physical machine.** All are from one virtual machine without a graphics card, and from CI runners | [FINAL-000](../testing/remaining-verification.md) |
| Screen readers, input methods, real graphics cards, 4K screens, loss of power | FINAL-000 |
| Start, memory and code order of the smaller program on Windows and macOS were not measured | FINAL-000, with P4E-900's builds |
| Memory and battery cannot be read on Windows and macOS without new `unsafe` code | [Asked](#p4h-017-owner) |
| The window on Windows [rose by 18 MiB](#p4h-019-hours) in four and a half hours, level in the last hour and a half, drawing in software on a runner. Not taken apart | The next session with `tools/perf/windows_heap.py` around the window, and FINAL-000 with a graphics card |
| The core on Windows rose by 0.9 MiB in four and a half hours, less than before and level at the end. [What of it is in use](#p4h-019-windows) nothing on the runner tells | Event traces of the heap on a machine with Microsoft's performance tools, with FINAL-000 |
| On macOS a new terminal [can be over at once](#p4h-019-terminal): 5 of 300 repeats on CI. The cause is not known | First package of Phase 4E that touches terminals, or at once if you prefer: keep the signal, repeat |
| What failed once and never again stays unexplained, with its instruments | [List](#p4h-014-once), every extended run |
| Why a line of 1 MB was 0.5 to 0.8 ms slower in the middle of the phase. The cause was never found; the line is faster now than before | Closed as unexplained |
| The first index of a large project takes two to three times as long, with the search index | The price of [searching faster](#p4h-017-index); it gives way to typing |
| Memory of the core with a small project, and right after a very large file | [Higher than before](#p4h-017-projects); in the window the smaller program outweighs it |
| GitHub lists 14 known faults in dependencies on `main`: ten in the build tools of the documentation site, four in the experimental window hosts. None is in the product; CI's own check of the product's dependencies passes | The hosts go with [question 7](#p4h-017-owner); the site's tools with its next update |
| The frozen WebView's check of its memory can fail by chance | [Asked](#p4h-017-owner) |
| Agents with and without Sorite: prepared, never run | [P4H-018](#p4h-018), needs approval |

### What earlier packages left to this one {#p4h-017-carried}

| Left | Result |
|---|---|
| Native and provider answers on the same questions | [Done](#p4h-017-matched) for Rust |
| What a profiler adds to the program it watches | [Measured](#p4h-017-tools) for three of the tools |
| Cost of the catalogue of recommended extensions | Ready [13 to 136 ms](#p4h-009-impact) after a folder opens, one reading at a time, nothing polls |
| Memory of the pages of agents and skills | [Measured](#p4h-017-tools) |
| Several shown views of the resource monitor | Nothing more to pay but drawing them: they [share one sampler](#p4h-017-cli), which costs [0.45 % of a processor](#p4h-011-measured) |
| Other language servers, one setting at a time; modes such as Economy, Adaptive and Full; a second server for more languages than C#; references of other target frameworks that csharp-ls misses on Windows; csharp-ls starting beside builds there | **Not done.** Each needs days with real projects, two of them on Windows. Proposed as a package of its own in Phase 4E ([question](#p4h-017-owner)) |

### For the owner {#p4h-017-owner}

Phase 4H ends here. These were the questions; the [answers](#p4h-017-decided) came on 2027-01-01.

| # | Question | Recommended |
|---|---|---|
| 1 | Accept Phase 4H with [what stays open](#p4h-017-limits), and go on with Phase 4E | Accept. What is left needs real machines, paid model runs or new permissions, not more of this phase |
| 2 | How Sorite is distributed: the eleven decisions of [ADR 0120](../adr/0120-distribution-architecture.md), with Linux from glibc 2.34 | As proposed. Accepting them buys, signs and publishes nothing |
| 3 | The [way of drawing](#p4h-016) stays | Yes, with real graphics cards as the open test |
| 4 | A [first paid run](#p4h-018-owner) of agents with and without Sorite: which model, which sign-in, how much money, and consent to send public source code | Eight runs, to learn cost and spread. Your own decision; nothing waits for it |
| 5 | Ask Anthropic to [cache prompts](#p4h-018-cache) | After question 4 has measured it |
| 6 | Language servers that [load less ahead](#p4h-010-rust): half of rust-analyzer's memory until the first whole search, which then takes 13 s, not 3 | Stay an experiment, off |
| 7 | The five requests of [P4H-013](#p4h-013-owner), and [memory and battery](#p4h-009-signals) on Windows and macOS | Remove the two experimental window hosts: four alerts go. The others are read-only system calls that need an exception each; take them one by one, when the platform is prepared for release |
| 8 | Windows: the [gap while a program starts paused](#p4h-019-gap) | Leave it until Rust can close it without new `unsafe` code |
| 9 | A package in Phase 4E for the [open work on language servers](#p4h-017-carried) | Yes, before the first extension that needs a server |
| 10 | The check of the frozen WebView's memory: judge what is left [after the engine was made to clean up](#p4h-019-webview), not before | Yes. It then finds held files, which it is for, and nothing else. Until you say so the limit stays |

Still waiting from earlier, and nothing depends on it: database tools (P4-028, P4-029), where P4-035B belongs, a picture for the program's icon, and the change to ADR 0066 that DS-018 needs.

### Decided by the owner on 2027-01-01 {#p4h-017-decided}

**Phase 4H is accepted with its open findings, and Phase 4E may begin. This is not an approval of a production release.** All outstanding checks stay required: physical machines, accessibility, reliability, security and distribution.

| # | Decision |
|---|---|
| 1 | Phase 4H accepted. The [terminal that ends at once on macOS](#p4h-019-terminal) stays open: say the signal and a failed wait at the next good moment, without weakening the test |
| 2 | All eleven decisions of [ADR 0120](../adr/0120-distribution-architecture.md) accepted, with glibc 2.34 as the oldest. The limits of the preview window on RHEL and its relatives stay documented. **No purchase, certificate, signing, publication or distribution to others is authorised** |
| 3 | The native way of drawing stays |
| 4 | The pilot of eight runs may be **prepared**. Before any paid request the owner approves, apart from this: exact model and version, client and sign-in, tasks, expected cost, a spending limit that is enforced, and what source is shared. Rules for the pilot: [P4H-018](#p4h-018-pilot) |
| 5 | Measure how well agents do first, then try Anthropic's prompt cache as an experiment |
| 6 | Loading less ahead stays an experiment, off. It is judged as part of an Economy mode (P4E-072) |
| 7 | Both unused window hosts are removed once nothing that is kept depends on them, and what was learned from them stays documented. Every exception for `unsafe` code is looked at on its own; there is no blanket one |
| 8 | The [gap while a program starts paused](#p4h-019-gap) on Windows is deferred, with its description and its tests |
| 9 | The package on language servers joins Phase 4E, before the first extension that depends on one: P4E-072 |
| 10 | The frozen WebView's check for kept documents may judge the memory **after** the engine cleaned up. Ordinary cleaning up is measured apart, so that a very late one is not hidden |

For Phase 4E the owner set [rules for performance and architecture](./phase-4e.md#performance-rules). The workloads of this report are its baselines.

### The pilot of P4H-018 {#p4h-018-pilot}

- Both arms keep the ordinary development tools. Sorite's abilities are the main thing that differs.
- Sessions of their own, the same revisions of each task, the same model and settings, a random order, and checks of correctness that do not depend on the agent.
- Runs that fail, run out of time or stay incomplete are recorded, never thrown away.
- Measured: correctness and regressions; time to completion; input, output and cached tokens; cost, and cost for each task solved; delay of tools and failed calls; language servers started without need; the highest and the remaining use of the whole process tree; the cost of preparing, cold and warm.
- Eight runs test the method and show the cost. They prove no gain in productivity.
- Phase 4E does not wait for it.

### Done after the acceptance {#p4h-017-followups}

**Both experimental window hosts are gone.** Searched before removing them: outside their own folder only two lines of the review rules and an example in a measuring script named them. They included the product's shell by path; nothing included theirs. The frozen WebView, the browser architecture (session host and transport) and every test stay as they were. What was learned is in [ADR 0028](../adr/0028-rendering-runtime-independence.md). GitHub's four alerts end when this reaches `main`.

#### How a terminal ended is now said {#p4h-017-terminal}

`TerminalExit` keeps the signal's name and an error while waiting. Both had become "exit code 1", which no program had given. The terminal says "Exited (signal: Hangup)", its tab "(ended)", and a task run in a terminal no longer claims an exit code then. The frozen WebView still shows the code. Test: `a_signal_that_ends_the_program_is_named`.

**A likely cause of the terminals that end at once on macOS, found by reading.** Sorite waits for the *end* of the shell, and when the wait answers it kills what is left of its group, then reads how it ended. On macOS that wait was seen to answer for a program that is only **stopped or continued** ([AG-012](./agentic-operation-validation.md)). Tasks knew that since December; terminals did not. Such an answer would make Sorite itself kill a healthy shell. That fits what was seen: code 1, an empty screen, "not killed by Sorite", and no failure when terminals were opened without this part. Tasks, terminals and supervised programs now share one wait that takes only a real end for an end (`a_stopped_program_goes_on`). **Whether it was the cause, CI's macOS has to show.**

Measured on CI's macOS on 2027-01-01 ([53101269656](https://github.com/rowan-smith/Sorite/actions/runs/53101269656), `5d4b9f44`):

| Question | Result |
|---|---|
| Does the wait for an end answer for a shell that was only stopped? | **Yes.** It said `stopped: true, exited: false` though only ends were asked for. The old code took that for an end |
| Does that happen by itself when a terminal starts? | Not seen: 0 of 1,000 |
| Repeats of the test that had failed | 100 of 100 passed |

So the wrong answer and what Sorite did with it are certain.

**It was not the whole cause.** The second set failed in its 38th pass ([53102836407](https://github.com/rowan-smith/Sorite/actions/runs/53102836407), `7a965e53`): one failure in 138 repeats since the correction, 5 in 300 before. That is too few to say that it became rarer. What is new is how the shell ended: **signal 9**, with an empty screen, no error while waiting, and Sorite had not closed the terminal.

Signal 9 comes either from outside, for example from macOS when it refuses a program, or from Sorite's own clean-up of the group after a wrong answer of the wait. To tell the two apart, `TerminalExit::before_cleanup` now keeps what the wait said before Sorite signalled anything, and the macOS job saves what the system's log says about ended programs when it fails. The defect stays open.

The third set ([53112495778](https://github.com/rowan-smith/Sorite/actions/runs/53112495778), `a61ab4f9`) had no failure of the terminal: 99 passes passed, and the first did not end in its 313 seconds because it was still compiling the tests. That was a fault of the job, which now builds first; the time for a pass is unchanged. Together that is one failure in 237 repeats since the correction. The defect stays open, because its cause is still not known.

#### The frozen WebView's check for kept documents {#p4h-017-webview}

It now judges the memory after the engine was made to collect, still with 80 MiB as the limit. Before that it waits up to two more minutes for WebKit to clean up by itself and reports after how many seconds it had. More than 80 MiB after 30 s without work is shown as a warning in CI, with that time, so a very late cleaning up stays visible. A run without figures fails. Tests: `tools/ci/test_memory_cycles.py`.

#### A deleted file missing from local history {#p4h-017-history}

Run 53101269656 failed once on Linux, in the WebView job: twenty seconds after a file was deleted, local history still did not list it. This was a defect of Sorite, not of the test or the machine:

| Found by reading the code | Now |
|---|---|
| A list of the stored copies that was read before a delete and arrived after it was kept for good. The deleted file was missing until something else changed the history. | What was read before a change is thrown away and read again. The same holds for a rename and for clearing. |
| While the store was busy, each question queued another reading of the whole store. This made the first fault likelier, and a full queue drops copies. | One reading waits, however often it is asked for. |
| Clearing a folder's history before the session had read it removed nothing and said nothing. | What is stored decides, and the copies are removed. |

Each has a test that fails without its correction. The limits and waiting times of the failed test are unchanged. That this order of events is what happened in the run is likely, not proven: the run's output does not show it.

#### A new advisory, fixed {#p4h-017-advisory}

RUSTSEC-2026-0752 came out on 2026-12-31: a program that *offers* a D-Bus service with `zbus` can lock up when it adds or removes an object during a call. In Sorite only the accessibility tree offers one. `zbus` 5.19.3 corrects it, and every program Sorite builds now has it. Its changes were read: no `unsafe`, no new package. No exception was needed.
