---
title: Phase 4E validation ledger
---

# Phase 4E — validation ledger

Evidence for [Phase 4E](./phase-4e.md). Each package adds a section: what was checked, how, and what is not verified. Figures are advisory and come from the machine named beside them.

## P4E-001: what the packages need, their order and the baseline {#p4e-001}

Done on 2027-01-01. All 71 queued packages were read and held against the code: the manifest (format 7), the registries, the contracts and the first-party extensions that exist. Nothing was built except this record.

### In short {#p4e-001-summary}

- **Two extensions need nothing new** (P4E-033 and 060), and most others need one or two additions. The additions repeat, so eleven shared ones serve the whole phase.
- **The first is for decorations** (G-D): twelve packages want to draw beside or behind code, and today a provider can only colour text and draw guides.
- **Language servers (P4E-072) come first**, before every extension that depends on one.
- **Order:** small tools, then contracts that others build on, then frameworks, then whatever acts outside the computer.

### What exists and is enough {#p4e-001-available}

| Need | What serves it |
|---|---|
| Discovery, turning on and off for everything or one workspace, settings | Manifest, registries and the Extensions view (ADRs 0070 to 0074) |
| Commands, keys, status items, schemas, run templates, themes, icons | Contribution tables of the manifest |
| Ending cleanly | `extension_disable`, 7 tests, passes on `5d4b9f44` |
| Boundaries between crates | `architecture` and `dependencies`, 12 tests, pass on `5d4b9f44` |
| Symbols, references, project model, framework facts, inspections, change impact | Shared index and `LanguageProvider`; extensions read them as capabilities |
| Running tools, builds and tests | Task, run configuration and test services, with workspace trust |
| Secrets, HTTP to addresses the person chose, Git, debugger, profiler, coverage, resource monitor | Shared services, each with its own limits |
| Suggested extensions for a project (P4-035) | Catalogue, one view, trust and compatibility checks. New packages add an entry and a fixture |
| Cheap answers first, and labels for partial or old ones | [Adaptive hybrid intelligence](../architecture/adaptive-hybrid-intelligence.md) |
| Tools an extension would like to have | Declared in the manifest, found or offered by the toolchain service, never installed without asking |

### What is missing {#p4e-001-gaps}

Proposals. Each is built by the first package that needs it, in the crate that owns it, with tests, and not earlier.

| Gap | Today | Smallest change | Owner | First |
|---|---|---|---|---|
| **G-D** Decorations | A provider colours text and draws guides from a scan of the lines. No text after a line, swatch, picture, mark in the margin or tint of a line, and no facts of the host such as problems or blame | Version 3: these five forms as data, with limits for each line and screen, and a provider that gets named facts beside the lines. The editor draws; the extension never does | `ide-contracts`, `ide-editor-view` | P4E-048 |
| **G-V** Views | A view from an extension can show a tree, table, list, text, Markdown or form. Richer ones are drawn by the desktop under the extension's id, as `sorite.ai` is | Keep this pattern. A command of a compiled-in extension may reach a handler in its crate. No drawing interface for extensions | `ide-extensions`, `ide-workbench` | P4E-027 |
| **G-G** Graphs | The architecture view lays out its own graph | One graph component with limits, keyboard use and a list as the alternative | `ide-workbench`, desktop | P4E-002 |
| **G-S** Storage | Settings and the session only | A store for each extension and workspace with a size limit, removed with the extension. No secrets in it | `ide-core` | P4E-036 |
| **G-E** Effects elsewhere | Connections and reviewed operations exist for Services | The same review, identity and "outcome unknown" rules for other kinds of connection | `ide-contracts`, `ide-services` | P4E-003 |
| **G-A** API contracts | None | One model of an API that frameworks provide and tools read | `ide-contracts` | P4E-017 |
| **G-F** Scaffolding | Templates of files, and tools such as `cargo new` | A plan of files and commands that the person reviews before anything is written | `ide-contracts`, `ide-core` | P4E-039 |
| **G-C** Component previews | The preview host shows documents | A component and its inputs as data, shown in the same isolated host, started on demand | `ide-contracts`, preview host | P4E-031 |
| **G-T** Large tables | Table view for bounded rows | Rows read in pieces, shared with the data tools | `ide-workbench` | P4E-052 |
| **G-B** Files that are not text | Opened as "not text" | Reading a bounded range, and decoders with limits on size and time | `ide-core` | P4E-032 |
| **G-L** Logs and traces | Output and container logs, each for itself | One bounded stream of events with time, source and links | `ide-contracts` | P4E-011 |

Two small ones: **G-P**, a step before text is pasted (P4E-051), and **G-I**, a model of injected services (P4E-061).

Database parts of P4E-015, 023 and 044 stay closed until the owner approves database tools (P4-028, P4-029).

### The order {#p4e-001-order}

Checked by a script against the dependencies that each package states. Optional ones may come later and are then added by the later package.

**1. Foundations**

| Place | Package | Needs beyond what exists |
|---|---|---|
| 1 | P4E-001 Baseline | nothing |
| 2 | P4E-072 Language servers | nothing |

**2. Small editor tools, after one shared addition to decorations**

| Place | Package | Needs beyond what exists |
|---|---|---|
| 3 | P4E-048 Error Lens | G-D |
| 4 | P4E-027 Colour Preview | G-D, G-V |
| 5 | P4E-040 Literal Hints | G-D |
| 6 | P4E-050 Unicode Inspector | G-D |
| 7 | P4E-033 Indent Guides | nothing |
| 8 | P4E-035 TODO Explorer | G-V |
| 9 | P4E-034 Git Lens | G-D, G-V |
| 10 | P4E-041 Dependency Version Lens | G-D |
| 11 | P4E-032 Icon Preview | G-D, G-B |

**3. Small local tools**

| Place | Package | Needs beyond what exists |
|---|---|---|
| 12 | P4E-007 Data Tools | G-V |
| 13 | P4E-052 Rainbow CSV | G-T |
| 14 | P4E-036 Bookmarks Plus | G-V, G-S |
| 15 | P4E-009 Regex playground | G-V |
| 16 | P4E-062 Cron Studio | G-D, G-V |
| 17 | P4E-051 Smart Paste | G-P |
| 18 | P4E-044 Scratchpad | G-V, G-S |
| 19 | P4E-043 Clipboard History | G-V, G-S, G-P |
| 20 | P4E-029 Gitignore Generator | G-V |
| 21 | P4E-037 Image Inspector | G-V, G-B |
| 22 | P4E-038 Font Inspector | G-V, G-B |

**4. Common contracts and the tools for building and testing**

| Place | Package | Needs beyond what exists |
|---|---|---|
| 23 | P4E-039 Project Scaffolder and File Templates | G-V, G-F |
| 24 | P4E-017 OpenAPI | G-V, G-A |
| 25 | P4E-016 ASP.NET Core | G-V, G-A |
| 26 | P4E-003 API Studio | G-V, G-A, G-S, G-E |
| 27 | P4E-002 Architecture | G-V, G-G |
| 28 | P4E-061 Dependency Injection Explorer | G-V, G-G, G-I |
| 29 | P4E-014 Test Lab | G-V, G-G, G-S |
| 30 | P4E-049 Coverage Lens | G-D |
| 31 | P4E-012 Binary Explorer | G-V, G-B |
| 32 | P4E-058 Hex Editor | G-V, G-B |
| 33 | P4E-059 JSON Schema Studio | G-V |
| 34 | P4E-065 Snapshot Testing | G-V, G-B |
| 35 | P4E-054 Build Detective | G-V |
| 36 | P4E-057 Generated Code Explorer | G-V |
| 37 | P4E-056 Memory Layout Explorer | G-D, G-V |
| 38 | P4E-055 Crash Lab | G-V, G-B |
| 39 | P4E-004 Code Health | G-V, G-S |
| 40 | P4E-013 Diagrams | G-V, G-G |
| 41 | P4E-008 Documentation | G-V |

**5. Frameworks**

| Place | Package | Needs beyond what exists |
|---|---|---|
| 42 | P4E-015 EF Core | G-V, G-G, G-F, G-E |
| 43 | P4E-031 React Explorer | G-V, G-G, G-C, G-F |
| 44 | P4E-045 CSS Explorer | G-V |
| 45 | P4E-046 Accessibility Lens | G-D, G-C |
| 46 | P4E-068 Blazor Explorer | G-V, G-C, G-F |
| 47 | P4E-067 Vue Explorer | G-V, G-C, G-F |
| 48 | P4E-066 Angular Explorer | G-V, G-C, G-F |
| 49 | P4E-060 Cucumber / Gherkin | nothing |
| 50 | P4E-022 Localization | G-V, G-T |
| 51 | P4E-025 Protobuf | G-V, G-A |
| 52 | P4E-069 Spring Boot | G-V, G-A, G-I, G-F |
| 53 | P4E-070 Django | G-V, G-F, G-E |
| 54 | P4E-010 Migrations | G-V |

**6. Services, investigation and effects outside the computer**

| Place | Package | Needs beyond what exists |
|---|---|---|
| 55 | P4E-006 Dev Environments | G-V, G-S |
| 56 | P4E-042 Resource Monitor Plus | G-V |
| 57 | P4E-005 Security | G-V |
| 58 | P4E-011 Observability | G-V, G-L, G-S |
| 59 | P4E-071 Aspire | G-V, G-G, G-L, G-E |
| 60 | P4E-026 Package Publisher | G-V, G-E |
| 61 | P4E-021 CI/CD | G-V, G-G, G-L, G-E |
| 62 | P4E-018 Kubernetes | G-V, G-G, G-L, G-E |
| 63 | P4E-028 Debug Insights | G-D, G-V, G-L |
| 64 | P4E-063 Email Preview | G-V, G-B, G-E |
| 65 | P4E-064 Service Mocking | G-V, G-A, G-E |
| 66 | P4E-053 Network Detective | G-V, G-E |
| 67 | P4E-020 Messaging | G-V, G-G, G-E |
| 68 | P4E-024 Request Journey | G-V, G-G, G-L |
| 69 | P4E-030 Minecraft Development | G-V, G-F, G-E |
| 70 | P4E-047 Game Development Tools | G-V, G-B, G-F |
| 71 | P4E-023 Query Profiler | G-V, G-G, G-E |

P4E-900, the acceptance, is last.

**Changes against the queue's own notes:** P4E-017 defines the model of an API, so it comes before P4E-016 and P4E-003, which use it. P4E-054 does not wait for P4E-021, which it names as optional.

### Proposals for the owner {#p4e-001-owner}

None of these stops the work. Until an answer comes, what is proposed here is used, and each can be changed later.

1. **Checkpoints.** The four the owner set stay: P4E-017, 016, 015 and 018, in this order. The proposed ones stay with them where a package acts outside the computer or runs foreign code. One more is proposed **after the second group**, when the shared addition to decorations and seven tools on it can be seen.
2. **On or off at first.** On for what only shows local facts on request. Off for what draws into the editor all the time, connects elsewhere, watches, or starts a tool. Suggested for projects it fits.
3. **P4E-002 and P4-031.** The architecture view that exists becomes the base of `sorite.architecture`. There is no second graph or index.
4. **Categories.** The existing ones are enough so far. A new one is proposed only when three extensions would use it.

### The baseline {#p4e-001-baseline}

**One machine for all of it:** the VM of [P4H-001](./phase-4h-validation.md#p4h-001-conditions). What the product needs by itself is in the [acceptance of Phase 4H](./phase-4h-validation.md#p4h-017-compare), whose workloads and raw data every package compares with:

| | Phase 4H, accepted |
|---|---|
| Memory, one small file, idle | 140 MiB |
| Memory, folder open, idle | 147 MiB |
| Memory, 50 files open | 178 MiB |
| Start until usable, warm | 108 ms |
| Interface work for a key, 100 KB file | 1.24 ms |
| Turn an extension off | 1.8 ms |

**Many inactive extensions together.** New: [`tools/perf/inactive_extensions.py`](https://github.com/rowan-smith/Sorite/blob/main/tools/perf/inactive_extensions.py). It installs made-up extensions with five commands, eight settings and a decoration each, all inactive, and starts the real program with one small file. Release build of `5d4b9f44`, five rounds in turns, middle values. Raw data: `data/phase-4e-001-inactive.json`.

| Installed and inactive | 0 | 50 | 200 | For each one |
|---|---|---|---|---|
| Memory at rest, MiB | 160.2 | 162.1 | 164.9 | 25 to 40 KiB (limit B-4: 64) |
| Start until usable, ms | 93.9 | 96.1 | 111.7 | 0.04 to 0.09 ms |
| Processor time of the whole run, 12 s at rest, s | 0.37 | 0.37 | 0.36 | nothing seen |

- **All 69 extensions of this phase, installed and inactive, would cost about 2 to 3 MiB and 3 to 6 ms at the start.** That is an estimate from these figures, for what they declare. Their code makes the program larger, and each package measures that.
- The spread between rounds is up to 3.5 MiB and 5 ms, so the figures for 50 are rough.
- The program had just been built; the system then counts its pages differently, so 160 MiB is not to be compared with the 140 above. Only the differences between the columns are.
- The first attempt was wrong: the opened file lay beside the made-up extensions, so Sorite indexed them as well. The script keeps them apart now.

**Others, from `sorite-perf` on the same build:** opening the first file of a language, and so turning its extension on, 0.3 ms; 100 times on and off again leaves the memory where it was (52.2 and 52.0 MiB); at rest 0.01 s of processor time in 10 s.

### Limits {#p4e-001-limits}

Linux on one virtual machine only. The needs of the packages were read from their text and will be read again when each begins. This package changed nothing that a person sees. Sorite's own CLI was not used for it; the next use is in P4E-072.

## P4E-072: language servers, first part {#p4e-072}

2027-01-01. Done: the inventory, the three modes with a setting, the idle life of servers in them, and C# with several target frameworks. Not done: one server for related projects, and what the last section lists. The package stays in the queue for that.

### In short {#p4e-072-summary}

- **Three modes can be chosen** (`language_servers.mode`, [guide](../guides/settings.md#language-server-mode)). **Adaptive is the behaviour from before and stays the default.**
- **The uses of a name are the same in all three**, with the real rust-analyzer and the real Pyright, in random order.
- **Most settings of servers save nothing worth having.** What saves most is starting again later (clangd, Java) and not running a server at all.
- **csharp-ls leaves out uses in the `#if` code of other target frameworks**, on Linux too, and its rename leaves them behind. Sorite now says so in both places.

### What servers cost {#p4e-072-servers}

`tools/perf/language_servers.py` starts a server as Sorite does, opens one file and asks for every use of one type until the answer stands still and the server is quiet. One setting changes at a time. Memory is that of the whole process tree. Two rounds, middle values; Java one round. Linux virtual machine with 4 processors; other work ran beside some of the runs, so times are rough and memory is the better figure. Every run: [raw data](./data/phase-4e-072-servers.json).

| Server (project) | Variant | First whole answer | Uses | Peak | Idle |
|---|---|---|---|---|---|
| rust-analyzer (ripgrep) | as Sorite starts it, first start | 6.1 s | 84 | 1,479 MiB | 1,089 MiB |
| | the same, build output there | 3.0 s | 84 | 958 | 958 |
| | no cache priming | 4.3 s | 84 | 880 | 880 |
| | no check on save, no build scripts, no macros, own targets only, no own diagnostics, fewer syntax trees | 2.7 to 3.2 s | 84 | 955 to 991 | the same |
| Pyright (flask) | as Sorite starts it | 1.7 s | 199 | 310 | 310 |
| | whole project checked | 1.9 s | 199 | 412 | 412 |
| | no library code for types; type checking off | 1.8 to 1.9 s | 199 | 309 to 312 | the same |
| TypeScript (ky) | as Sorite starts it | 0.8 s | 49 | 333 | 299 |
| | no second server for syntax | 0.5 s | 49 | 221 | 201 |
| | no automatic type packages | 0.8 s | 49 | 300 | 250 |
| | both | 0.4 s | 49 | 188 | 147 |
| clangd (fmt) | as Sorite starts it, no index yet | 7.2 s | 62 | 696 | 671 |
| | **started again, index on disk** | **0.3 s** | 62 | **210** | **205** |
| | two workers; one worker | 10.7 s; 18.2 s | 62 | 462; 286 | 458; 286 |
| | no clang-tidy; preambles in memory | 8.1 s | 62 | 654; 679 | 648; 679 |
| | no background index | 0.4 s | **20** | 152 | 149 |
| csharp-ls (MediatR) | as Sorite starts it | 6.2 s | 171 | 522 | 407 |
| | conserving collector | 5.9 s | 171 | 527 | 415 |
| Roslyn (MediatR) | as Sorite starts it | 5.3 s | 171 | 623 | 441 |
| | open files only; no analysers; conserving collector | 5.1 to 5.3 s | 171 | 620 to 627 | 429 to 487 |
| Eclipse JDT LS (gson) | as Sorite starts it | 15.5 s | 847 | 2,153 | 1,758 |
| | no automatic build | 12.9 s | 847 | 1,627 | 1,627 |
| | started again | 6.5 s | 847 | 1,484 | 1,484 |
| | at most 512 MiB of heap | ended before it answered | | | |

What follows from it:

- **clangd without its background index is fast and wrong** (20 of 62 uses). It is not offered in any mode.
- **Cache priming** is worth 8 % here and half of the memory in a project as large as Sorite ([P4H-010](./phase-4h-validation.md#p4h-010-rust)). Economy turns it off; the experiment stays what it was, off.
- **TypeScript's second server** exists so that syntax questions are answered while a large project loads. The project here is small, so what its absence costs in a large one is not known. It stays.
- **TypeScript runs `npm install`** for type packages when a JavaScript file uses a package without types. Turned off, one fixture had 2 completions in place of 20. That changes answers, so no mode does it silently. The owner was asked; the [guide](../languages/javascript.md#limits) says that it happens.
- **Features of a server that Sorite could switch off** because something else answers (type checking and library types in Pyright, analysers in Roslyn, native diagnostics in rust-analyzer) save almost nothing. None is switched off.

### The modes {#p4e-072-modes}

| | Economy | Adaptive (default) | Full |
|---|---|---|---|
| Before it is asked | rust-analyzer fills no caches ahead | as before | Pyright checks files that are not open |
| A server with hidden files only | stops after 10 minutes, on every system | stops when memory is short (Linux) | as Adaptive |
| A server without files | 30 s, or 300 s in the Rust profile | the same | 30 minutes |
| What returning costs | a start: the column "first whole answer" above | the same | the same |
| Answers to a question | the same | the same | the same |

Stopping in Economy never touches text: an unsaved edit survives it in the test. A server that somebody waits for, or that an agent's analysis holds, is not stopped. The person is told once per server and session.

**Tests:** `economy_stops_the_server_of_files_hidden_for_ten_minutes`, `loading_less_ahead_restarts_the_server_and_can_be_taken_back` (now also through the modes), `rust_analyzer_finds_the_same_uses_in_every_mode`, `pyright_finds_the_same_uses_in_every_mode`. Only rust-analyzer and Pyright start differently in a mode, so only they have such a test.

**Found on the way:** the search in the settings listed the pages **Languages and Frameworks** and **Build, Execution and Deployment** only when the query matched their tool lists, never for their settings. Corrected, with a test.

### C# with several target frameworks {#p4e-072-csharp}

A project built for `net10.0` and `netstandard2.0`, with a use in the `#if` code of each. csharp-ls finds three of four places, Roslyn all four. After csharp-ls's rename the compiler reports the forgotten use, and only for the other framework. Sorite cannot make csharp-ls read both, so a provider can now say what it leaves out (`LanguageProvider::leaves_out`, contract 3.58). **Find References**, implementations, calls and subtypes show it as an incomplete answer; the rename preview names it before anything is applied; agents get it with `sorite.references`. Two tests with the real servers hold both facts. Not examined: diagnostics of the framework that is not selected, and csharp-ls on Windows.

### Related projects {#p4e-072-related}

Two Cargo workspaces of this repository that share crates, one run each:

| | Memory |
|---|---|
| A rust-analyzer for each, as today | 1,262 + 1,554 = 2,816 MiB |
| One for both | 2,090 MiB |

One server saves a quarter. It also applies one toolchain and one set of features to both, and today each workspace can have its own. So it may be shared only where these agree, and has to be split when they stop agreeing. A server is found by project root (`ServiceKey`), which seven source files construct; that is where the work lies. Not built yet.

### Sorite's own CLI, session 52 {#p4e-072-cli}

Question: what would sharing a server touch? Seven calls. `indexed_symbols` named the declaration, but only the third time it was asked; the first two answers said that the index was still being built. rust-analyzer needed 126 s over three waits to read this repository; then `references` gave 150 uses in 17 files in 4.9 s, with a note of what can be missing. A text search for the constructor gave the seven files at once and was enough to size the work. So for this question the cheap source would have been enough, and a language server was started for more than was needed.

### Questions for the owner {#p4e-072-owner}

1. **Should Adaptive do more by default?** Recommended: no change. Economy's 10 minutes could be used in Adaptive later, once it has been lived with.
2. **Keep the experiment beside Economy?** Recommended: remove `experiments.servers_load_less` once Economy is accepted, since Economy does the same and more.
3. **TypeScript's downloads of type packages**: asked on a card.

### Limits and what is left {#p4e-072-limits}

- One server for related projects, where toolchain and features agree.
- clangd started again once its first index is on disk: 696 to 210 MiB here. Economy reaches this only when a file has been hidden.
- Promotion of native answers: none proposed. What is native and what a server answers stays as in [who answers](../architecture/language-analysers.md#precedence).
- Linux on one machine. Windows and macOS run the tests of the modes in CI; memory was not measured there. Small and medium projects, two rounds, Java one.

### CI {#p4e-072-ci}

Extended run [53106713888](https://github.com/rowan-smith/Sorite/actions/runs/53106713888) on `98904b44`, the state before this package: every job passed on Windows and macOS, and on Linux every job but one. "Rust (Linux)" ran out of disk while it linked its last test program; every test before that had passed. The test script now deletes programs that have run when less than 15 GB are free (`make_room` in `tools/ci/selection.py`). In the frozen WebView, 6.3 MiB stayed after a forced collection; it did not collect by itself during the check.

## P4E-048: Error Lens {#p4e-048}

2027-01-01. Done, off by default until the owner decides.

### In short {#p4e-048-summary}

- **Problems stand at the end of their line**, with a tint, and a click opens the fixes that Quick Fix… offers. [Guide](../guides/editor-appearance.md#error-lens).
- **It finds nothing itself.** It shows what servers and analysers reported, from the same list as the Problems window.
- **The shared way for this is version 3 of the decorations contract** ([ADR 0073](../adr/0073-editor-decoration-providers-and-nesting-colour-roles.md#version-3)): a note, a tint and a mark, from facts the core has. The next editor tools use it. Pictures come with the package that needs them.

### What was asked and what shows it {#p4e-048-evidence}

| Asked | Shown by |
|---|---|
| Severity, source, code, number of others, counted once when two tools say the same | `a_line_shows_its_worst_problem_and_counts_the_others` |
| Settings for severity, length, place and display, per language | `settings_choose_where_and_how_much`; the scopes are in the manifest |
| Dead while off | `error_lens_is_bundled_off_and_dead_while_off` |
| Stale problems | `notes_follow_edits_and_go_with_their_problem`: the note moves with its text at once and goes with the problem |
| Hostile text: control characters, reversed text, very long messages | `what_a_provider_returns_is_bounded_and_harmless` |
| Never moves the caret or covers code; wrapped lines, right to left, wide characters, tabs, empty lines | `a_note_follows_its_line_without_moving_anything` compares every glyph and caret with and without the note |
| Cut at the edge, left out without room, folded lines, scrolled sideways | `a_note_is_cut_at_the_edge_and_left_out_without_room` |
| The whole message, and the fixes | `a_problem_beside_its_line_opens_its_fixes`, in the real window |

### Cost {#p4e-048-cost}

Optimised build, the window drawn in the test harness, a Dockerfile with a problem on each of its 2,000 lines (the analyser reports 1,000 of them), 400 frames each, two rounds. Linux, one machine.

| | Off | On |
|---|---|---|
| A frame, nothing moves, median | 8.54 and 8.45 ms | 8.78 and 8.79 ms |
| A frame while scrolling, median | 9.25 and 9.16 ms | 9.36 and 9.36 ms |
| A frame while scrolling, 95 of 100 below | 9.46 and 9.35 ms | 9.73 and 9.75 ms |

So a screen full of problems costs 0.1 to 0.35 ms a frame. Without problems in the file the call returns at once, and it holds no memory between frames, starts no process and keeps no timer.

### Sorite's own CLI, session 53 {#p4e-048-cli}

Question: does anything besides the editor draw decorations, and so need the new ones? Six calls, 1.0 s, 7 KiB. `indexed_symbols` found the function on the third try; until then it said that the index was still being built. One text search gave the answer: the editor is the only place in the product. No language server was started. The frozen WebView was not searched for its own way to draw them; it does not show notes.

### Question for the owner {#p4e-048-owner}

On or off from the start: asked on a card. Recommended: off, like the rainbow extensions, since it draws into the editor all the time.

### Limits {#p4e-048-limits}

- Places that belong to a problem elsewhere in the code are not named: the core does not keep them for a document's problems.
- A screen reader does not read the notes in the text. The Problems window has them.
- The debugger's values stay before the note on the same line.
- Notes stand at the end of the line only; there is no block under the line.
- Start time, memory and program size with this one extension were not measured apart: it adds one manifest, whose cost is in [the baseline](#p4e-001-baseline).

### CI {#p4e-048-ci}

Extended run [53116916052](https://github.com/rowan-smith/Sorite/actions/runs/53116916052) on `b02e916e`: every job that ran passed, on Linux, Windows and macOS. The jobs started only by hand did not run.

## P4E-027: Colour Preview {#p4e-027}

2027-01-01. Done, off by default under the same rule as Error Lens until the owner decides.

### In short {#p4e-027-summary}

- **A sample stands before each colour** in style sheets, pages and code, or beside the line number. Clicking it, or **Change Colour…** at the caret, opens a picker. [Guide](../guides/editor-appearance.md#colour-preview).
- **The picker** takes typed text, mouse and arrow keys, changes the notation, shows the contrast with the rule's background and offers the file's other colours. A change is one step to undo.
- **No process, no server, no new dependency.** The colours come from the scan that Rainbow Brackets uses ([ADR 0073](../adr/0073-editor-decoration-providers-and-nesting-colour-roles.md#swatch)).
- **CSS, SCSS, Less, HTML and SVG have a name now.** They were plain text. `sorite.web-files` (data only) names them and their comments.

### What was asked and what shows it {#p4e-027-evidence}

| Asked | Shown by |
|---|---|
| The formats, light passing through, colours a screen cannot show | five tests in `ide-contracts` (`colour`) |
| Only real colours: not selectors, comments or words in text | tests of `colours` in `ide-editor-decorations`; `each_kind_of_file_has_the_colours_it_writes` |
| Settings, and edits seen at once | `settings_and_edits_show_at_once` |
| Dead while off | `off_nothing_of_it_is_left`, `off_there_are_no_colours` |
| Large files and very long lines | `a_line_has_a_bounded_number_of_samples`; the measurement below |
| Picker: notation kept or changed, one step to undo | `a_change_keeps_the_notation_and_is_one_step`, `every_colour_survives_the_picker` |
| A place that is no longer there | `a_stale_place_is_not_written_over` |
| Contrast only where the background is known | `contrast_is_with_the_one_other_colour_of_the_rule` |
| Mouse, keyboard alone, text that is no colour | `a_colours_sample_opens_its_picker`, in the real window |
| A sample beside the number sets no breakpoint | `a_sample_in_the_gutter_is_no_breakpoint`, in the real window |

### Cost {#p4e-027-cost}

Optimised build, Linux, one machine. The window drawn in the test harness, a style sheet with three colours on each of 2,000 lines, 400 frames each, two rounds:

| | Off | On |
|---|---|---|
| A frame, nothing moves, median | 8.88 and 8.79 ms | 9.06 and 9.07 ms |
| A frame while scrolling, median | 9.56 and 9.52 ms | 10.04 and 10.05 ms |
| A frame while scrolling, 95 of 100 below | 9.99 and 10.05 ms | 10.82 and 10.53 ms |

So a screen full of colours costs 0.2 to 0.5 ms a frame. In a sheet of 50,000 lines and 150,000 colours, an edit and the 60 lines of the screen take 0.14 ms at the top and 0.42 ms in the middle. After a jump to the middle the samples appear after 43 ms of reading, spread over 18 steps so that the window stays free.

### Sorite's own CLI, session 54 {#p4e-027-cli}

Question: does anything already treat `css` or `html` by name, so that naming these files changes it? Four calls, 0.7 s, 1 KiB. Only the archive viewer does, with the same names. Two limits showed. A search of the whole repository stops at 32 MiB and says before which file, so `extensions` needed a call of its own. And the copy that the CLI opens has committed files only, so this package's own new files were not in it. No language server was started.

### Question for the owner {#p4e-027-owner}

On or off from the start: the package proposed on. It is off for now, as the other extensions that draw into the editor all the time are. The answer for [Error Lens](#p4e-048-owner) can count for both.

### Limits {#p4e-027-limits}

- Variables, Tailwind classes, `color()`, `color-mix()` and texts put together in code have no sample. Nothing is guessed.
- Other languages are not read yet.
- The palette belongs to the open file, up to 1,000 lines on each side; it cannot be exported.
- A screen reader does not read the samples in the text. Change Colour… and everything in its popup have names.
- The frozen WebView shows no samples.
- Start time, memory and program size with this one extension were not measured apart.

### CI {#p4e-027-ci}

Push run [53122311289](https://github.com/rowan-smith/Sorite/actions/runs/53122311289) on `2974540b`: every job that ran passed. "Extension host (macOS)" got no machine and did not run, so the run counts as failed. It ran and passed in the next push run, on `d2f05824`.

## P4E-040: Literal Hints {#p4e-040}

2027-01-01. Done, off by default under the same rule as Error Lens until the owner decides.

### In short {#p4e-040-summary}

- **After a number stands what it means**: the name of an HTTP status, a date, a duration or a size. [Guide](../guides/editor-appearance.md#literal-hints).
- **The name decides, never the number alone.** `TIMEOUT_MS = 90_000` has a hint, `x = 90000` has none. A name that could mean two things has none either.
- **Explain Number** lists what any whole number or date can mean, for the person to choose from. Each line can be copied. The file is not changed.
- **No process, no server, no new dependency.** The numbers come from the scan that Rainbow Brackets uses ([ADR 0073](../adr/0073-editor-decoration-providers-and-nesting-colour-roles.md#explained)). Only the meaning and the value go to the window, which writes the text.

### What was asked and what shows it {#p4e-040-evidence}

| Asked | Shown by |
|---|---|
| Known conversions are exact; 1,024 and 1,000 apart; overflow and negative numbers | five tests in `ide-contracts` (`quantity`) |
| Statuses, times and units only where the name says so | `names_say_what_a_number_is`, `names_fall_into_words` |
| Nothing for a number alone or an unclear name | `a_number_alone_or_an_unclear_name_says_nothing` |
| Any text is read without failing | `any_text_is_read_without_failing` |
| Settings for each kind, and edits seen at once | `each_kind_can_be_turned_off_and_edits_show_at_once` |
| Dead while off | `off_nothing_of_it_is_left` |
| Large files and very long lines | `a_line_has_a_bounded_number_of_hints`; the measurement below |
| An unclear unit is the person's choice | `a_number_without_a_unit_shows_its_readings`, `what_the_code_says_comes_first` |
| Dates with and without a zone | `dates_with_and_without_a_zone` |
| Mouse, keyboard alone, copying, and the command while off | `a_numbers_hint_opens_its_readings`, in the real window |

### Cost {#p4e-040-cost}

Optimised build, Linux, one machine. The window drawn in the test harness, two hints on each of 2,000 lines, 400 frames each, two rounds:

| | Off | On |
|---|---|---|
| A frame, nothing moves, median | 8.85 and 8.78 ms | 9.28 and 9.21 ms |
| A frame while scrolling, median | 9.46 and 9.44 ms | 10.17 and 10.08 ms |
| A frame while scrolling, 95 of 100 below | 11.88 and 10.65 ms | 12.81 and 12.66 ms |

So a screen full of hints costs 0.4 to 0.7 ms a frame. In a file of 50,000 lines with two hints on each, an edit and the 60 lines of the screen take 0.30 ms at the top and 0.47 ms in the middle. After a jump to the middle the hints appear after 28 ms of reading, spread so that the window stays free.

### Sorite's own CLI, session 55 {#p4e-040-cli}

Question, for the Unicode Inspector that comes next: where does Sorite already decide which characters are invisible or change the direction of text? Six calls, 1.5 s, 8 KiB. Five crates do, each with a list of its own, and the lists differ. The next package therefore starts with one shared list. Two limits showed. Looking for the characters needs their codes, because the lists have no common name. And the symbol index was still being built 1.5 s after the folder was opened; it said so instead of answering "nothing". No language server was started.

### CI {#p4e-040-ci}

Extended run [53126405633](https://github.com/rowan-smith/Sorite/actions/runs/53126405633) on `d2f05824`: every job that ran passed, on Linux, Windows and macOS. The jobs started only by hand did not run.

### Question for the owner {#p4e-040-owner}

On or off from the start: the package proposed no default for it. The answer for [Error Lens](#p4e-048-owner) can count for this one too.

### Limits {#p4e-040-limits}

- Times are in UTC. The local time zone is not shown, so its doubtful hours are not either.
- Explain Number offers a date only between 1990 and 2100.
- The hint stands after the number. There is no display beside the line number or on hover.
- The second part of a call is not read, as in `setTimeout(run, 90000)`, and no types are asked for: that would need a language server.
- Status numbers that are not registered have no hint; an application's own are not known.
- A screen reader does not read the hints in the text. Explain Number has names for everything.
- The frozen WebView shows no hints.

## P4E-050: Unicode Inspector {#p4e-050}

2027-01-01. Done, off by default until the owner decides.

### In short {#p4e-050-summary}

- **Characters that cannot be seen, or that look like others, are marked where they stand.** [Guide](../guides/editor-appearance.md#unicode-inspector).
- **Inspect Characters** says what any character is, lists the file's other places and offers changes, each one step to undo.
- **Ordinary writing is left alone**, in any language: a letter is never marked only because it is not ASCII.
- **One list of hidden characters for all of Sorite.** Five crates had lists of their own, and they differed: the Arabic letter mark, which reorders text, passed in extension manifests and in notes at the end of a line. It no longer does.
- **No process, no server, no new dependency.** The facts are a table of 441 KiB made from Unicode 17.0's own files ([ADR 0073](../adr/0073-editor-decoration-providers-and-nesting-colour-roles.md#suspect)).

### What was asked and what shows it {#p4e-050-evidence}

| Asked | Shown by |
|---|---|
| Code point, name, category, script, escape | `characters_have_their_names`, `categories_and_scripts`, `a_character_says_what_it_is`, `escapes_follow_the_language` |
| No width, direction, unusual spaces, control characters | `what_cannot_be_seen_is_found`, with a "Trojan Source" comment |
| Look-alike letters, with the version of the data | `letters_of_another_script_in_an_ascii_word` |
| Right use told from suspicious use | `ordinary_writing_is_left_alone`: Russian, Persian, Hindi, Hebrew, Japanese, accents, emoji of several characters, a keycap, a flag |
| Normal form | `text_is_composed_as_unicode_says`; once by hand, all cases of Unicode's `NormalizationTest` 17.0 (`all_of_unicodes_cases`) |
| Whole graphemes | `marks_and_emoji_stay_whole` |
| Changes with a check and undo | `changes_are_made_and_undone`, `a_selection_can_be_composed` |
| The file's list, bounded, and the byte order mark | `the_files_places_are_listed_and_bounded` |
| Settings by kind, edits seen at once, every kind of file | `each_kind_can_be_turned_off_and_edits_show_at_once`, `every_kind_of_file_is_read` |
| Dead while off | `off_nothing_of_it_is_left` |
| Very long lines | `a_line_has_a_bounded_number_of_marks` |
| Mouse, keyboard alone, and the command while off | `a_marked_character_opens_the_inspector`, in the real window |

### Cost {#p4e-050-cost}

Optimised build, Linux, one machine. The window drawn in the test harness, 2,000 lines, 400 frames each, two rounds. "Marked" has two marks on every line:

| Median of a frame | Off | On |
|---|---|---|
| Ordinary file, nothing moves | 8.99 and 8.87 ms | 8.47 and 8.33 ms |
| Ordinary file, scrolling | 9.53 and 9.45 ms | 9.24 and 8.99 ms |
| Marked file, nothing moves | 10.05 and 10.12 ms | 10.29 and 10.26 ms |
| Marked file, scrolling | 11.21 and 11.04 ms | 11.02 and 11.01 ms |

An ordinary file shows no cost. That it was even 0.3 to 0.5 ms faster with the extension on is not explained and is not claimed as a gain. A screen full of marks costs up to 0.2 ms.

In a file of 50,000 lines, an edit and the 60 lines of the screen take 0.06 ms in an ordinary file and 0.12 ms with two marks on each line. After a jump to the middle of the marked file the marks appear after 13 ms of reading. The program grows by the table, 441 KiB.

### Sorite's own CLI {#p4e-050-cli}

Session 55 was for this package; it is [recorded with Literal Hints](#p4e-040-cli). It found the five lists.

### CI {#p4e-050-ci}

On `9e2296cc`: the push run [53130282013](https://github.com/rowan-smith/Sorite/actions/runs/53130282013) and the extended run [53130301016](https://github.com/rowan-smith/Sorite/actions/runs/53130301016). Every job that ran passed, on Linux, Windows and macOS. The jobs started only by hand did not run.

### Question for the owner {#p4e-050-owner}

On or off from the start. The package proposed on, and here that is the recommendation: it draws nothing in an ordinary file, and it is of use exactly when nobody thought of turning it on.

### Limits {#p4e-050-limits}

- Sorite opens files in UTF-8 only. For any other file it says where the first wrong byte is; the bytes themselves are not shown.
- A word written in another script altogether is not marked, even where it could be read as an English one.
- Dashes, quotation marks and other signs that look like ASCII ones are not marked, except the Greek question mark. Inspect Characters says what they are.
- The places are in the inspector and not in the Problems window.
- **Write as** is right inside a text in quotes only; the inspector does not check where the character stands.
- A screen reader does not read the marks in the text. Inspect Characters has names for everything.
- The frozen WebView shows no marks.

## P4E-033: Indent Guides {#p4e-033}

2027-01-01. Done. It extends Rainbow Indents and keeps its name, id, settings and default (off).

### In short {#p4e-033-summary}

- **The active guide is the block the parser sees**, also on the line that opens it or closes it. [Guide](../guides/editor-appearance.md#rainbow-indents).
- **Text in quotes, comments and directives no longer disturb the guides.** Before, one line of text at the margin ended every guide around it.
- **Mixed tabs and spaces can be marked**, where the depth of a line depends on the tab size. Off by default.
- **No second engine, no process, no new dependency** ([ADR 0073](../adr/0073-editor-decoration-providers-and-nesting-colour-roles.md#block)).
- **A defect found on the way:** whatever is drawn behind text, the selection too, was too short when it ended with a tab. It was seen in a screenshot for the guide and is corrected.

### What was asked and what shows it {#p4e-033-evidence}

| Asked | Shown by |
|---|---|
| Guides from the parser, `if` and `else` apart | `a_line_is_in_the_block_it_opens_closes_or_stands_in` (Rust), `blocks_of_a_language_without_braces` (Python), `a_directive_and_a_closing_tag` (C, TSX) |
| Indentation where the parser has no answer | `guides_use_visual_columns_and_the_active_run_follows_the_caret`, `the_active_guide_is_the_block_the_parser_knows` |
| Text, comments, directives | `text_and_comments_disturb_no_guide` |
| Mixed and ambiguous indentation | `blanks_that_depend_on_the_tab_size_are_marked`, `mixed_indentation_is_marked_when_asked_for` |
| Text the lexer cannot follow | `a_lexer_that_gives_up_leaves_the_indentation` |
| Old settings and behaviour unchanged, dead while off | the tests of EM-005B, unchanged |
| The real window | `the_active_guide_is_the_parsers_block_and_mixed_blanks_are_marked`, and the older `rainbow` tests |
| The tab at the end of a range | `a_range_that_ends_with_a_tab_is_as_wide_as_the_tab`, which fails without the correction |

### Cost {#p4e-033-cost}

Optimised build, Linux, one machine, a file of 50,000 lines with the active scope and the marks on (`what_guides_cost`). "Indentation alone" is the same text in a file whose language has no lexer, as it was for every file before:

| | Indentation alone | With the lexer |
|---|---|---|
| An edit and the 60 lines of the screen, top | 0.06 ms | 0.09 ms |
| The same in the middle | 0.16 ms | 0.24 ms |
| First guides after a jump to the middle | 15 ms | 22 ms |

After an edit the parser's block arrives in 28 ms. That is nearly all the parser reading the edit, which it does for the syntax colours anyway, and it happens beside the window's own thread. Off, as it is at first, nothing of this runs. No process is started, on or off.

### Sorite's own CLI, session 56 {#p4e-033-cli}

Question, for the TODO Explorer that comes next: what does Sorite already have for it, and where? Ten calls, 0.6 s, 5 KiB. TODO Highlights is a manifest with one pattern and one command, and no code. So it marks the word in text and names as well as in comments, and its command inserts `//` in every language, Python too. Both are for the next package to correct. What showed as limits: the symbol index was still being built and said so, so two of four questions about names had no answer; and one file over 256 KiB was left out of a search, which the answer said without naming it. No language server was started.

### CI {#p4e-033-ci}

The push run [53134025335](https://github.com/rowan-smith/Sorite/actions/runs/53134025335) on `0f8800a6` failed in one test on Linux, `the_foundations_cost_nothing_until_used_and_leave_nothing_behind`: it found a thread `index-store` in a window where nothing was used. The cause is a race in the test, not Indent Guides and not a worker that stays. That thread opens the index on disk once and ends; the test looked after a fixed 300 ms. With each write to the disk held up by 250 ms the old test fails 5 times in 5, with the same message. The test now waits until that one errand has ended, at most 10 s, and its list of allowed threads is the same as before. With the same slow disk it passes.

The extended run [53134238601](https://github.com/rowan-smith/Sorite/actions/runs/53134238601) on `0f8800a6` passed on Linux and macOS. On Windows two tests failed, neither about Indent Guides:

- **`files_read_right_after_a_change_are_confirmed_together`: a small defect in the index.** A file read within two seconds of a change is looked at once more later. Times are compared in whole seconds, but the second look came after 2.1 s. So when files were written on both sides of a full second, the later ones were looked at too early and needed a third look. Nothing wrong was ever shown; it cost one more write. The second look now comes after 3.1 s. `files_on_both_sides_of_a_second_are_confirmed_together` failed in the same way before, on Linux too.
- **`a_drawing_that_does_not_end_costs_its_pack_not_the_others`: the test.** It took 200 ms for "too long". Linux counts the time a thread worked, Windows and macOS only the time that passed, so a pause of the machine was enough to condemn a good icon pack. The test now says itself when the time is over, and the two drawings that end cannot be late. In the product the limit is 2 s and unchanged. Without a count of the work, a pause of 2 s in the middle of a drawing can still set an icon pack aside until Sorite starts again on Windows and macOS.

### Limits {#p4e-033-limits}

- Languages without a grammar in Sorite have the active scope from their indentation, as before.
- The lexer reads the languages of Rainbow Brackets, without JSX. While a quote or comment is not closed yet, the lines after it count as its text, as in the colours.
- A tab-indented line under one with tabs and aligning spaces is not marked, though its depth depends on the tab size too.
- Two views of one file show the scope of the same caret, the file's. Folded lines have no guide.
- The frozen WebView shows neither the guides nor the marks.

## P4E-035: TODO Explorer {#p4e-035}

2027-01-01. Done. It extends TODO Highlights and keeps its id, its command and its default (on). The name people see is TODO Explorer now.

### In short {#p4e-035-summary}

- **Only comments count.** Before, `TODO` in a text or a name was marked too. [Guide](../guides/todo-explorer.md).
- **A window lists the markers of the whole folder**, by file, project or word, with a filter. Nothing is read before it is opened.
- **A word can be changed and a comment removed from the list**, after a review and with undo.
- **Insert TODO Comment writes a comment of the language.** It wrote `//` in every file, Python too.
- **No second scanner, index or watcher, no process, no new dependency** ([ADR 0073](../adr/0073-editor-decoration-providers-and-nesting-colour-roles.md#markers)).
- **Searches for a choice are faster everywhere:** the text index now answers patterns such as `TODO|FIXME`, which used to read every file.
- **A gap found by measuring:** a file changed by another program in a folder that is not open never reached the list, because such folders are not watched. The list is now read again when the window gets the focus back.

### What was asked and what shows it {#p4e-035-evidence}

| Asked | Shown by |
|---|---|
| Comments against text and code; a guess where a language has no comments | `the_list_and_the_editor_agree_and_strings_do_not_count` |
| Words, urgency, case as settings | `the_words_are_settings_and_both_follow_them` |
| Edits, files, deletions, a second folder | `the_list_follows_edits_files_and_folders` |
| Closed folders | `coming_back_to_the_window_reads_the_closed_folders` |
| Reviewed change and removal, undo, a file that changed meanwhile | `changes_are_proposed_checked_and_undone` |
| The comment of each language | `a_comment_is_inserted_as_the_language_writes_it` |
| Bounds, and saying so | `a_folder_full_of_them_is_cut_and_says_so` |
| Off is dead | `off_is_dead` |
| The index for a choice | `a_choice_asks_for_each_of_its_branches` |
| The real window | `the_todo_explorer_lists_opens_and_changes`, and the two scenes of the guide in light and dark |

Some older tests expected that nothing marks text from the start, or count the views. They now turn this extension off first, or name it.

The full check stopped once at `disabling_stops_the_debug_sessions_of_its_languages_only`, which has nothing to do with this package. The cause was the test: its second debugged program ended by itself, so its session could be over before the test looked. With 300 ms of waiting it failed at once. That program now stays until it is stopped, and the test waits those 300 ms, so a session that Sorite ends by mistake is still found.

### Cost {#p4e-035-cost}

Optimised build, Linux, one machine (`what_markers_cost`): a file of 50,000 lines, and a folder of 5,000 files with 200 lines each.

| | |
|---|---|
| An edit and the 60 lines of the screen, top | 0.08 ms |
| The same in the middle | 0.19 ms |
| The list of the folder, every file read | 178 to 210 ms, beside the window's own thread |
| One changed file until it is in the list | 118 ms, of which 100 ms are the watcher's pause |
| The shown window asking when nothing changed | 0.01 ms |

The editor's marks were on before this package as well, as a pattern. What is new at the start is one view in a list. Off, neither runs.

### Sorite's own CLI, session 57 {#p4e-035-cli}

Question, for Git Lens that comes next: what does Sorite have for who changed a line, and where? Ten calls, 0.8 s, 30 KiB, no language server. The answer is most of it: `vcs_history.rs` in the core holds annotations of documents and revisions, limits, and the history of lines, and the AI's context already reads them. What showed as limits: a search for "blame" found almost nothing, because Sorite's code says "annotate", and no tool offers the other word; the symbol index was still being built for the first two questions and said so; and the agents' text search takes literal text only, so the faster choice above does not reach it.

### Questions for the owner {#p4e-035-owner}

- Should `NOTE` be marked from the start, quietly? It is not now; it can be added in the settings.
- In files without comments, such as plain text, a word is marked as a guess. Should only comments be marked there, so nothing?

Both stay as they are until there is an answer.

### CI {#p4e-035-ci}

The push run [53141866635](https://github.com/rowan-smith/Sorite/actions/runs/53141866635) and the extended run [53141911079](https://github.com/rowan-smith/Sorite/actions/runs/53141911079) on `a62d3655` failed in two tests:

- **`the_page_reads_the_core_list`, on all three systems: a small defect of this package in the frozen WebView.** Its page took the new panel into its list of views, and would have shown an empty one, as it has nothing to draw there. It leaves the panel out now, like the other views that are native only, and the test's list names it. The checks before the push had not run the tests of that program.
- **`files_read_right_after_a_change_are_confirmed_together`, on Windows:** the defect in the index that [Indent Guides' runs](#p4e-033-ci) had found already. Its correction came after this commit.

### Limits {#p4e-035-limits}

- Text that goes on in the next line of a comment is not part of the marker.
- In a language known by its comment marks alone, a comment mark inside a text of several lines counts as a comment.
- While you stay in Sorite, a change in a closed folder, by a task for example, shows after **Read All Files Again**.
- The list holds 5,000 markers and leaves out files over 2 MiB, as Find in Files does. It says both.
- The frozen WebView shows the marks as the old background and has no list.

## P4E-034: Git Lens {#p4e-034}

2027-01-01. Done. A new extension, `sorite.git-lens`, off until the owner decides.

### In short {#p4e-034-summary}

- **The line you are on says who changed it last**, when and with which message. [Guide](../guides/version-control.md#git-lens).
- **A click opens the details**: the change against the commit before, the commit in the history, the history of the symbol, and a review that the message names.
- **No second reader of Git.** The note and the column of line annotations share the core's answer, its limits and its lane ([ADR 0073](../adr/0073-editor-decoration-providers-and-nesting-colour-roles.md#last-change)).
- **Typing no longer starts Git, for the column either.** Each pause did before. Sorite asks about the file on disk once and then only compares the texts.
- **It names no one it cannot know.** In a shallow copy Git gives every older line to the oldest commit there is, and Git's own output does not say which of the two it means. Sorite reads which commits are cut off.

### What was asked and what shows it {#p4e-034-evidence}

| Asked | Shown by |
|---|---|
| Author, age or date, message, as settings | `a_note_says_who_when_and_why_as_asked_for`, `times_are_in_the_largest_unit_that_fits` |
| Staged and unsaved lines, a rename, other line ends, an unknown file, compared with Git | `git_lens_agrees_with_git` |
| Shallow history and `.mailmap` | `a_cut_off_history_and_other_names_are_told`, `where_the_history_is_cut_off_no_one_is_named` |
| No Git for each line or edit, and the column beside it | `the_carets_line_says_who_changed_it_and_edits_do_not_ask_again` |
| Only the file with the focus | `passing_by_asks_nothing` |
| Off is dead | `git_lens_is_dead_while_off_and_leaves_nothing` |
| The real window: popup, keyboard, comparison | `git_lens_says_who_changed_the_line_and_shows_the_change`, and the two scenes of the guide in light and dark |

Several folders and submodules are repositories of their own in Sorite. There is no test of the note for them.

### Cost {#p4e-034-cost}

Optimised build, Linux, one machine (`what_the_last_change_costs`): files of 500 and 20,000 lines with 20 commits each.

| | 500 lines | 20,000 lines |
|---|---|---|
| The first answer, after the 0.4 s in which nothing is asked | 85 ms | 147 ms |
| After an edit, beyond the same wait, without a program | 15 ms | 16 ms |
| A frame, on | 0.007 ms | 0.005 ms |
| A frame, off | nothing measurable | nothing measurable |

Off, version control is not even looked for. On, it is one Git process for a file you stay in.

### Sorite's own CLI {#p4e-034-cli}

Session 57 was asked for this package before it began; what it answered and where it fell short is [with TODO Explorer](#p4e-035-cli).

### Question for the owner {#p4e-034-owner}

- Should Git Lens be on from the start? The plan proposed on, with the note in the line off. The note is what the extension is, so it is off as a whole for now.

### CI {#p4e-034-ci}

The push run [53145785097](https://github.com/rowan-smith/Sorite/actions/runs/53145785097) on `d53a7c64`: everything that ran passed on Linux, Windows and macOS, except the list of panels in the frozen WebView, the defect of [TODO Explorer's runs](#p4e-035-ci) whose correction came after this commit.

### Limits {#p4e-034-limits}

- Only the line of the caret has a note. For every line there is the column, **Toggle Line Annotations (Blame)**. The column still names the author of the oldest commit in a shallow copy.
- There is no link to the commit on the website of its host, only to reviews that the message names.
- The note says who changed the line last, not who wrote the code around it. A commit that only moved or reformatted a line counts as its last change, as in Git.
- The frozen WebView does not show the note.

## P4E-041: Dependency Version Lens {#p4e-041}

2027-01-01. Done. A new extension, `sorite.dependency-version-lens`, off until the owner decides.

### In short {#p4e-041-summary}

- **A manifest says beside each dependency** which version is in use, what is newer and whether the requirement allows it, and how many advisories there are. [Guide](../guides/dependencies.md#version-lens).
- **Nothing is asked by itself.** Notes come from files, and from the outdated check and the audit that the person ran. Both are the existing operations of [ADR 0086](../adr/0086-package-operations.md), with their plan and consent.
- **The popup plans, it does not do**: an update, a check or an audit opens as a plan in the Dependencies window.
- **No second parser, graph or comparison of versions.** The Dependencies window's graph already knew the place of every requirement; what is newer is what the package manager named ([ADR 0073](../adr/0073-editor-decoration-providers-and-nesting-colour-roles.md#requirements)).
- **A defect found on the way**: **Update** and **Remove** in the Dependencies window named a Maven or Gradle package by its artifact alone, which was refused. They now use its coordinates.

### What was asked and what shows it {#p4e-041-evidence}

| Asked | Shown by |
|---|---|
| Declared and resolved version, a missing package, each ecosystem | `every_ecosystem_places_its_requirements` (Cargo, npm, Python, NuGet, Maven, Conan) |
| Newer versions and advisories only after an approved question, with their time; an answer about another version does not count | `the_version_lens_says_what_was_asked_and_follows_the_lines`, and the tests of `version_lens` |
| Lines that move while the file is edited | the same test |
| No read, no program without a manifest in front; off is dead | `the_version_lens_reads_a_manifest_only_while_it_is_on` |
| Maven's names | `every_ecosystem_places_its_requirements`, which plans a removal by both names |
| The real window: popup, keyboard, lock file entry, a check that is only planned | `the_version_lens_says_what_is_used_and_asks_only_through_a_plan`, and the two scenes of the guide, for which npm's registry was really asked |

### Cost {#p4e-041-cost}

Optimised build, Linux, one machine (`what_the_version_lens_costs`): a Cargo project with 50 and with 1,000 direct dependencies, 40 lines in view.

| | 50 packages | 1,000 packages |
|---|---|---|
| The first answer, after the manifest is shown | 1 ms | 17 ms |
| A frame, on | 0.03 ms | 0.05 ms |
| A frame after an edit | 0.03 ms | 0.04 ms |
| A frame, off | nothing measurable | nothing measurable |

The first version took 0.2 to 0.4 ms a frame. It looked up the place of each line in the text anew and compared it with every requirement; now it goes along the lines once and finds a requirement by its text. On the way, reading a setting of any extension while the editor draws no longer writes out all colours of the theme first.

Off, no manifest is read for it, and what was read goes when it is turned off. On, it starts no program.

### Sorite's own CLI {#p4e-041-cli}

Session 58. Two questions. Who else plans a change by a package's bare name, as the Dependencies window did? And, for Icon Preview that comes next, what draws SVG and what looks into `node_modules`? Seven calls, 0.8 s, 12 KiB, no language server. The first answer is complete: one other place, the removal of an unused dependency, and that one has the package manager's own name already. The second named the checked renderer of icon packs at once. Limits: the search leaves out files over 256 KiB, among them the desktop's largest ones, and says so; and the symbol index had just started and said that too.

### CI {#p4e-041-ci}

On `28d0c70b`. The push run [53152558518](https://github.com/rowan-smith/Sorite/actions/runs/53152558518) passed. In the extended run [53152934641](https://github.com/rowan-smith/Sorite/actions/runs/53152934641) everything that ran passed on Linux and macOS, and three tests failed on Windows:

- **`files_read_right_after_a_change_are_confirmed_together`: the test stopped waiting too early.** It waited for the first confirmation and an idle index. A folder that is read again on the way confirms some files before the others are due, and then both hold while files are left. Forced on Linux: one confirmation, idle, three files left. The index now says how many are left, and the test waits for none.
- **`the_carets_line_says_who_changed_it_and_edits_do_not_ask_again`: most likely the test.** It wrote the file after the folder was watched. A change on disk is a reason to ask again, and its notice can come after the 400 ms that the test gave it. The file now has its text before the folder is opened. This was read from the code and not reproduced.
- **`an_agents_build_is_approved_from_the_agents_window`: unresolved.** The build still ran after 15 s. Whether it was slow or stood still is not in the log. The limit stays; a failure now prints what the build had said until then.

### Question for the owner {#p4e-041-owner}

- Should Dependency Version Lens be on from the start? It costs little and asks nothing, but it puts a note on many lines of a manifest, so it is off for now.

### Limits {#p4e-041-limits}

- The answers are kept until Sorite closes, not on disk. There is no expiry; an answer older than a day says its age.
- A line that is being edited has no note until the file is saved.
- Where one package stands in two tables of a manifest, only one of the lines has the note.
- Newer versions and advisories exist only where the package manager can say so: [what each ecosystem does](../architecture/package-operations.md#what-each-ecosystem-does). Go has no dependency support in Sorite yet.
- Gradle, vcpkg and requirements files use the same path, but the test of all ecosystems does not include them.
- The frozen WebView does not show the notes.

## P4E-032: Icon Preview {#p4e-032}

2027-01-01. Done. A new extension, `sorite.icon-preview`, off until the owner decides.

### In short {#p4e-032-summary}

- **The SVG that a line names or writes is drawn beside it**: files beside the open one, those a web project serves, those of installed packages, and `<svg>` elements in pages and components. [Guide](../guides/editor-appearance.md#icon-preview).
- **A click, or Show Icon at Caret, shows it larger** on a light and a dark ground, with its box, its colours and its file, or says why it cannot be drawn.
- **Nothing new draws SVG.** It is the checked renderer of icon packs, with its refusals and limits ([ADR 0073](../adr/0073-editor-decoration-providers-and-nesting-colour-roles.md#pictures)).
- **Nothing is fetched, run or read outside the open folder**, links included.

### What was asked and what shows it {#p4e-032-evidence}

| Asked | Shown by |
|---|---|
| Local SVG and references that can be resolved without running anything | `a_path_means_the_file_that_the_project_would_use` |
| No scripts, outside references, `foreignObject` or unbounded work | `nothing_outside_is_read_and_a_refusal_is_said`, `what_it_holds_is_still_checked`, and the corpus and random inputs of `ide-svg` |
| Parts that a program decides are not guessed | `what_a_program_decides_is_not_guessed`, `a_component_writes_its_names_another_way` |
| Stale places, changes in the text and on disk | `an_element_is_drawn_as_it_is_written_and_follows_the_text`, `a_change_on_disk_is_followed`, `a_name_without_a_file_shows_nothing_and_an_edit_closes_the_popup` |
| Off is dead | `off_is_dead` |
| The real window: drawing, click in the text and beside the line number, keyboard, names for screen readers, opening the file | `a_named_icon_is_drawn_and_opens_larger`, `a_click_on_an_icon_shows_it_larger`, and the two scenes of the guide in both themes |

### Cost {#p4e-032-cost}

Optimised build, Linux, one machine (`what_icon_preview_costs`): a page with one icon on each line, 40 lines in view. These are the questions to the core; the time the graphics card takes is not in them.

| | 40 icons | 1,000 icons |
|---|---|---|
| All icons in view, from turning it on | 22 ms | 22 ms |
| A frame, on | 0.06 ms | 0.07 ms |
| A frame, off (the other decorations) | 0.02 ms | 0.03 ms |
| The slowest frame while going through the whole file | 0.10 ms | 0.84 ms |

Reading, checking and drawing happen on background threads. Only icons in view are read. At most 256 icons and 4 MiB of them are known at a time, and turning it off drops them all. It starts no program.

### Sorite's own CLI {#p4e-032-cli}

Session 59. Two questions. Does anything else draw SVG, or call the checked renderer in another way? And, for Data Tools that comes next, which parsers and encoders are there already? Seven calls, 1.4 s, 6 KiB, no language server. It confirmed one renderer with two callers, and found that Base64 is written twice: a decoder in the debugger and an encoder in the HTTP client, which Data Tools should share. Limits: a folder `.` is refused, where leaving the folder out is what works, and a search of everything stopped at 32 MiB in the data of the documentation and said so.

### CI {#p4e-032-ci}

On `95b912a1`. In the push run [53159092614](https://github.com/rowan-smith/Sorite/actions/runs/53159092614) everything that ran passed; the macOS Rust job never got a machine and is unverified there. The extended run [53159707368](https://github.com/rowan-smith/Sorite/actions/runs/53159707368) passed on Linux and macOS, real tools included. On Windows three tests failed, none because of Sorite:

- **`files_read_right_after_a_change_are_confirmed_together`**: the early end of the wait that [the runs before](#p4e-041-ci) had found. Its correction came after this commit.
- **`a_click_on_an_icon_shows_it_larger`: the test did not wait.** It waited for two drawings before it clicked the one beside the line number, but the popup opened before had drawn the second. Shown on Linux: two are there before the setting changes. It now waits for one more than those.
- **`a_process_ended_while_being_sampled_reads_as_ended`: the test ended the process too early.** It gave the reading thread 50 ms to open the process. That thread came later, and was told rightly that the process had ended. The process is now ended only after its first reading.

### Questions for the owner {#p4e-032-owner}

- Should Icon Preview be on from the start? The package proposed it. It is off for now, like the other additions to the editor, because it puts room before the names of icons.
- Which icon libraries should come first? Those that install SVG files already work by their path. Libraries that give components, such as lucide-react, need a reader for each, and none is there.

### Limits {#p4e-032-limits}

- Short forms of paths such as `@/icons` are not followed.
- An `<svg>` with a style sheet or a picture in it is refused.
- A colour that a program decides is shown as the colour of the text.
- There is no command to copy an icon's text; **Open File** leads to it.
- Plain text files show no icons, as a path there is often only an example.
- The frozen WebView does not show them.

## P4E-007: Data Tools {#p4e-007}

2027-01-01. First part done, and the table for CSV files with [Rainbow CSV](#p4e-052); the package stays open for XML and the rest listed below. A new extension, `sorite.data-tools`, off until the owner decides.

### In short {#p4e-007-summary}

- **One window, eight tools**: query (JSONPath), convert and compare JSON, YAML and TOML, make data from an example or a JSON Schema, encode, decode, hash, and read a web token. [Guide](../guides/data-tools.md).
- **It works on the open file, its selection or a text typed into the window**, and changes a file only with **Replace**, as one step to undo.
- **One reader.** JSON, YAML and TOML are read by the parser that the editor already has, so the places of results are those of the document. Queries, conversion, comparison and the rest are functions in a crate of their own without access to files, processes or the network.
- **No new library.** JSONPath, the writers and the made-up data are our own code; `sha2` and `serde_json` were there.

### What was asked and what shows it {#p4e-007-evidence}

| Asked | Shown by |
|---|---|
| JSONPath with live results and a way to the place | `the_examples_of_the_standard`, `slices_and_comparisons_follow_the_standard`, `a_wrong_query_says_where`, `places_are_those_of_the_document`, `the_data_tools_ask_about_what_is_open` |
| Conversion with a word for what does not come along | `every_format_comes_back_through_the_others`, `hard_texts_survive_yaml_and_toml`, `what_a_conversion_loses_is_said` |
| Comparison whatever the order, with a choice for lists | `a_comparison_sees_values_and_not_their_writing`, `items_of_lists_are_matched_as_asked`, `two_formats_are_compared_by_what_they_say` |
| The same made-up data from the same seed, bounded | `made_data_keeps_to_its_schema_and_its_seed`, `data_like_an_example_has_its_names_and_kinds` |
| Tokens: times in words, a signature only with a key | the token tests of the crate, `what_is_typed_is_saved_nowhere` |
| Encodings and hashes as other programs make them | the encoding and hash tests of the crate, `a_hash_is_that_of_the_saved_file` |
| Bounds on hostile input | `a_small_text_that_stands_for_a_lot_is_refused` (aliases of YAML that grow, deep nesting, size) |
| Nothing logged, kept or sent | `nothing_that_was_asked_is_in_the_debug_text`, `what_is_typed_is_saved_nowhere`; the crate depends on `serde_json` and `sha2` alone |
| Off is dead | `off_is_dead` in `tests/data_tools.rs` of the workbench |
| The real window | `the_data_tools_ask_about_what_is_open`, and three scenes of the guide in both themes |

### Cost {#p4e-007-cost}

Optimised build, Linux, one machine, one run (`what_data_tools_cost`): a JSON list of small objects. All of it happens on a background thread.

| | 0.1 MiB, 1,353 objects | 1 MiB, 13,036 objects |
|---|---|---|
| Query that looks at every object | 4 ms | 38 ms |
| To YAML | 4 ms | 34 ms |
| Compare with a changed copy | 6 ms | 59 ms |
| All four hashes | 1 ms | 8 ms |

A list of 100,199 such objects (7.9 MiB) has more than the half million values that are allowed, and is refused after 0.13 s with that reason. Hashes of it take 66 ms. While the window is not shown, or the extension is off, there is no question, no answer and no work. It starts no program. The whole-program memory and start of this build were not measured apart.

### Sorite's own CLI {#p4e-007-cli}

Session 60. One question: what is there already for the parts that come next, XML and CSV? Five searches of `crates/`, 0.17 to 0.29 s each, no language server. Answer: the XML parser `roxmltree` is already used by the coverage reader, the languages and the SVG check, each refusing document types; nothing reads CSV; nothing knows XPath. What helped: three "No matches" that could be trusted, as the one file that was not searched was counted. What did not: a search for `delimiter` also gave a whole schema file of one line.

### Decided on the way {#p4e-007-decided}

- **Base64 stays where it is written.** Session 59 suggested to share it. There are five small copies, and they differ on purpose: the debugger refuses what Data Tools reads, the HTTP client encodes from a shifted start to find secrets, the source maps have another use of the digits. Sharing them would tie five crates together for about twenty lines each.
- **The folder is `extensions/productivity/`**, not the proposed `tools/`, because a folder has to be one of the known categories.

### CI {#p4e-007-ci}

The push run [53162552471](https://github.com/rowan-smith/Sorite/actions/runs/53162552471) on `ccec65d9` passed on Linux, macOS and Windows.

### Questions for the owner {#p4e-007-owner}

- Should Data Tools be on from the start? The package proposed it. It adds one button to the right bar and does nothing until opened.
- Checking XML against an XSD needs a library that is not there. Should one be looked for, or should XML stop at formatting and XPath?

### Left for the next parts {#p4e-007-left}

- XML: formatting and XPath. CSV: a filter for one column, and a field changed in the table itself (now: click it and change it in the editor).
- A tree of a JSON file that follows the caret. Until then the **Structure** window shows one.
- Larger files than 8 MiB, and the 50 MB file that the package names.
- Checking against a schema exists in the editor and has no place in this window.

### Limits {#p4e-007-limits}

- JSONPath has no `match` and `search`, and says so.
- Tokens signed with a key pair are shown, not checked.
- The signature, its key and the texts are in memory while Sorite runs, as in any editor.
- The frozen WebView does not show the window.

## P4E-052: Rainbow CSV {#p4e-052}

2027-01-01. A new extension, `sorite.rainbow-csv`, off until the owner decides, and the table that Data Tools still lacked.

### In short {#p4e-052-summary}

- **In the editor**: each column of a CSV or TSV file in its colour, records and quotes that do not fit in the error colour, the caret's column by name in the status bar and on hover, and commands from field to field, from record to record and from mistake to mistake. [Guide](../guides/csv.md).
- **In Data Tools**: the same file as a table, ordered by a column and filtered. A click goes to the field.
- **One reader** for both, `ide_text::delimited`: quoted separators, doubled quotes, line ends inside quotes, and where each field stands. No new library.
- **Nothing but what is shown is read**, on a background thread, and again 200 ms after the last change.

### What was asked and what shows it {#p4e-052-evidence}

| Asked | Shown by |
|---|---|
| Quoted separators, doubled quotes, records over several lines, byte order mark, Windows line ends | the tests of `delimited.rs`, `a_field_has_the_colour_of_its_column`, `a_caret_has_a_column_with_a_name` |
| The separator found, and set by the person | `the_separator_is_the_files_or_the_persons`, `what_is_typed_is_read_again` |
| Ragged records and wrong quotes, with the exact place | `an_index_finds_the_records_and_what_is_wrong`, `records_that_do_not_fit_are_marked` |
| Name, number, count and steps | `a_caret_has_a_column_with_a_name`, `a_csv_file_has_columns_and_is_a_table` |
| The table, ordered and filtered | `records_are_shown_in_the_chosen_order`, `a_filter_looks_at_what_fields_say`, `a_csv_file_has_columns_and_is_a_table` |
| The colours keep to lines in view and to small states between them | the shared limits of the decoration providers: 13 bytes of state a line, and no colour in lines over 4,096 characters |
| An old reading gives no wrong place | `what_is_typed_is_read_again`: places and steps wait for the new text |
| Off is dead | `off_means_gone`: no file type, colours, status, commands or reading |

### Cost {#p4e-052-cost}

Optimised build, Linux, one machine, best of five: a file of 8 MiB with 108,852 records of eight fields. All on a background thread.

| | |
|---|---|
| Find every record and mistake | 28 ms |
| The table as the file has it | 32 ms |
| Ordered by a column | 74 ms |
| Filtered | 90 ms |
| Memory of the records' places | 1.5 MiB |

With the extension off, and with another kind of file in front, there is no reading and nothing is kept. It starts no program. The memory and start of the whole program were not measured apart.

### Sorite's own CLI {#p4e-052-cli}

Session 61, three searches of `crates/`, 0.12 to 0.13 s each in Sorite, no language server. Question: who else takes the end off a line, and does it agree with the new reader? It did not: the editor ends a line at characters such as U+2028 too, but the decoration host takes off only `\n` and `\r`, so the colours would have called a correct field wrong there, while the count of mistakes did not. Both now use `without_break`, with a test. The answer named the one file that it did not search.

### Decided on the way {#p4e-052-decided}

- **Mistakes have a tint behind them.** The error colour alone looks much like the fifth column. The tint is for every computed error, so unmatched brackets of Rainbow Brackets have it too.
- **The colours are those of bracket levels**, so that themes and the person's own choice count for both.
- **The first record is a header** when each of its fields has text and none is a number.

### Questions for the owner {#p4e-052-owner}

- Should Rainbow CSV be on from the start? The package proposed it. The cost is nothing until a CSV file is open; it does change how such files look.

### Limits {#p4e-052-limits}

- **Columns are not lined up in the editor.** That needs a way to draw space that is not in the text, which the editor does not have for whole columns. The table shows them lined up. Left open.
- Lines over 4,096 characters have no colours, records over 1 MiB no column, files over 64 MiB no reading, and the table takes 32 MiB.
- After two million records the reading stops and says so.
- The frozen WebView shows the colours only.

## P4E-036: Bookmarks Plus {#p4e-036}

2027-01-01. A new extension, `sorite.bookmarks-plus`, off until the owner decides. Sorite had no bookmarks before, so there was nothing to take over.

### In short {#p4e-036-summary}

- **Marked lines** with a name, a group, a number from 0 to 9 and a note. A ribbon or the number stands left of the line, beside a breakpoint if there is one. [Guide](../guides/bookmarks.md).
- **They stay with their line** through edits, undo, and renames and moves in Sorite. After a change from elsewhere the line is looked for by what it said.
- **No guessed line.** When the line cannot be told, the bookmark says so, and choosing it opens the file only.
- **A window** with a filter, groups and the words of the chosen bookmark, and commands to mark, name, step and go to a number.
- **Sharing** as a text that the person saves and opens: paths inside the folder, all entries or none.

### What was asked and what shows it {#p4e-036-evidence}

| Asked | Shown by |
|---|---|
| Names, numbers, groups, notes, search, next and previous, marks beside the line | `bookmarks_are_named_followed_and_listed`, `a_number_has_one_bookmark` |
| Anchors that follow edits, renames and moves | `a_bookmark_stays_with_its_line`, `moved_lines_and_files_are_kept` |
| Missing or ambiguous lines are said, not guessed | `a_file_changed_elsewhere_keeps_what_can_be_found`, `bookmarks_are_named_followed_and_listed` |
| Import and export with checks, no way out of the folder | `a_list_is_shared_and_checked` |
| Kept over a restart; a damaged or newer file is left alone | `a_damaged_file_is_left_alone`, and the restarts in the other tests |
| Off is dead, and keeps them | `off_means_gone_but_kept` |
| Accessible | every control of the window has a name; rows are a tree with level and state |

### Cost {#p4e-036-cost}

Optimised build, Linux, one machine, three runs: the most a workspace can have, 2,000 bookmarks, all in one file of 100,000 lines (`what_bookmarks_cost`).

| | None | 2,000 |
|---|---|---|
| A line typed above all of them, median | 0.006 ms | 0.098 ms |
| The same, 95 of 100 | 0.007 to 0.019 ms | 0.117 ms |
| The marks of a file, each frame | nothing | 0.03 ms |
| Import, with the check of each line | | 31 to 34 ms |

Off: the file is not read, and there is no timer and no work for an edit. On and without bookmarks: one small read when a folder opens. It starts no program and no language server. The memory and start of the whole program were not measured apart.

### Sorite's own CLI {#p4e-036-cli}

Session 62. Two questions: does every rename and move in Sorite reach the bookmarks, and who else keeps lines of files? Seven searches, 1.0 s, 12 KiB, no language server. The answer to the first is yes: the two places that move open documents, the Explorer's and the one for reviewed changes, tell the bookmarks too. To the second: breakpoints are kept by line number and nothing moves them (see below). What was in the way: a search for a function name also lists 80 uses in tests, and there is no way to ask for uses outside tests.

### Decided on the way {#p4e-036-decided}

- **Kept with the person's settings, not in the project**, as breakpoints are. A shared list is a file only when the person makes one.
- **Numbers are not shared**: they are the person's keys.
- **The form stands beside the list.** The first version was below it and hid the note, which the test of the window found.
- Keys: `Ctrl+Alt+K`, `Ctrl+Alt+N`, `Ctrl+Alt+P`. They give way to keys that are taken.

### Questions for the owner {#p4e-036-owner}

- Should Bookmarks Plus be on from the start? The package proposed it. It costs next to nothing and adds three keys and one window.

### Limits {#p4e-036-limits}

- **Breakpoints do not move with edits.** Found here, not changed here: a breakpoint stays at its line number when lines are added above it while no debugger runs. The way bookmarks follow could serve them too.
- A click beside the line number sets a breakpoint, also on a marked line. Bookmarks are set by key, command or window.
- A bookmark belongs to a saved file in the open workspace. 2,000 at most.
- The frozen WebView has neither the window nor the marks.

### Continuous integration {#p4e-036-ci}

Push runs 53167784765 (`70d4a6e7`) and 53170880241 (`70826a77`) passed. The extended run 53170931208 on `70826a77` covers the first part of P4E-007, P4E-052 and this package. Everything passed on Linux and macOS, and on Windows everything but one test:

- `what_is_typed_is_saved_nowhere` (Data Tools) reads every file that Sorite keeps and could not read one: another handle had a part of it locked (error 33). The test had closed the workspace just before. Windows [does not say when it unlocks a file](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-lockfileex) whose handle was closed with a lock held, which is how Sorite gives up the lock of its recovery folder. That this was the file is likely, not proven: the test did not name it. It now waits up to 5 seconds for such a file, names it when it stays locked, and still reads every one.

## P4E-009: Regex Playground, first part {#p4e-009}

2027-01-01. Extends `sorite.regex`, which stays on as before. The first part has Rust's engine, as decision D-6 orders it. The engines of other languages need the owner's answer to [ADR 0121](../adr/0121-regex-engines-of-other-languages.md), so the package stays open.

### In short {#p4e-009-summary}

- **A window** with the pattern, its flags, a text with its matches marked, the groups of each, and the text after a replacement. [Guide](../guides/regex-playground.md).
- **Test cases**: lines that should match and lines that should not, saved with the pattern in a file that the person chooses.
- **From code and back**: a pattern is read from its string or from between slashes in Rust, Python, JavaScript, TypeScript, Java, C# and C++, and goes back the way that language writes it, after a review.
- **An explanation** in words, and what other engines do otherwise.
- **One engine, always named.** For code of another language the window says that its program uses another one.

### What was asked and what shows it {#p4e-009-evidence}

| Asked | Shown by |
|---|---|
| Matches, groups, replacement | `matches_groups_and_replacements_are_the_engines`, `a_pattern_is_taken_from_code_tried_and_put_back` |
| Open from code, escapes there and back | `a_pattern_is_taken_and_put_back_as_each_language_writes_it` (Rust, Python, Java, C#, JavaScript, TypeScript), `only_a_string_or_a_regular_expression_is_offered` |
| Test cases, saved | `each_line_can_be_a_case`, `a_pattern_and_its_cases_are_saved_and_read` |
| Limits, and the last question counts | the tests of `play.rs`, `the_last_question_counts` |
| A stop is never "no match" | the answer says why it stopped; a replacement that was cut off is refused |
| The engine and its version are true | `the_engine_is_named_as_it_is` compares the name with the lock file |
| Off is dead | `nothing_is_left_when_the_extension_goes` |

The notes on other engines were checked on 2027-01-01 with the real Python 3.13, Node 22, Java and .NET 11 on one machine: `\d`, `\w`, `\s`, `.` and `$` at line ends, `(?P<name>…)`, and a pattern whose time doubles with each character.

### Cost {#p4e-009-cost}

Optimised build, Linux, one machine, median of 9 (`what_a_question_costs`), for the longest text of 64 KiB, with a replacement:

| Pattern | Time |
|---|---|
| Four groups, 1,000 matches | 1.0 ms |
| No match, upper and lower case the same | 0.4 ms |
| A repetition in a repetition | 0.4 ms |
| 1,500 words to choose from | 4.9 ms |

The worst case that the limits allow is one search of about 6 seconds: a pattern that fills the allowance, on a long text. It runs in the background, and only the next question waits for it.

Nothing is asked while the window is not shown, and the question and its answer are forgotten then. What was typed stays until Sorite ends. No timer, no program, no language server. The memory and start of the whole program were not measured apart.

### Found on the way {#p4e-009-found}

- **A stopped question blocked the next one** in the first version: a background job that is taken back before it starts ended without a word to the playground. The test of the last question found it.
- `files_on_both_sides_of_a_second_are_confirmed_together` (indexing) failed once in a full check, on a machine with a nearly full disk: the files were read more than a second after they were written, and then need no second look. The test now makes them anew in that case; what it demands is unchanged.
- The counts of commands by origin in `tests/commands.rs` took every command but two for a built-in one. The test now counts those of each origin.

### Sorite's own CLI {#p4e-009-cli}

Session 63. One question: does the fault of the stopped question exist elsewhere? Three searches, 0.3 s, 8 KiB, no language server. The answer is no: jobs are taken back in four places, and none of the other kinds that keep a question are among them. What helped: every place of a name in one answer. What was in the way: nothing this time. The search finds names, not meaning, so the matches still had to be read.

### Decided on the way {#p4e-009-decided}

- **The window asks when typing stops** for 0.15 seconds, and at once for a choice.
- **The engine reaches the core through `ide-languages`**, the one crate that may know the crates of languages. No new dependency.
- **Saved patterns are ordinary files.** Sorite keeps no list of them.
- **The menu entry is there only in a string or a regular expression**, as far as the colours of the code say. The command says why when there is nothing to open.

### Questions for the owner {#p4e-009-owner}

- May Sorite start Python, Node, Java or .NET for one question each, and which first? [ADR 0121](../adr/0121-regex-engines-of-other-languages.md#questions) recommends Python and JavaScript.

### Limits {#p4e-009-limits}

- Patterns with look-around and back references are refused: Rust's engine has neither.
- Flags that stand in the code as arguments, such as `re.I`, are not read. Only those of JavaScript's `/…/i` are.
- The opened pattern belongs to the text as it was. After an edit of that file it has to be opened again before it can go back.
- The frozen WebView does not have the window.

### Continuous integration {#p4e-009-ci}

The extended run 53182265350 on `493efde8` covers this package and P4E-062. Linux passed. On Windows everything passed but one test:

- `the_engine_is_named_as_it_is` compares the engine's name in the window with the version in `Cargo.lock`. It looked for two lines with a line feed between them, and Git on Windows checks that file out with CRLF. The product was right and the test was not. It reads both line endings now.

On macOS the preview host and the WebView passed. The Rust tests were not run: GitHub never gave that job a machine. They are not verified there.

Of the push runs, 53176215203 (`91c6945e`) had its macOS Rust job cancelled, and 53182222207 (`493efde8`) failed only because the macOS extension host job never got a machine. Neither had a failing test.

## P4E-062: Cron Studio {#p4e-062}

2027-01-01. New bundled extension `sorite.cron`, off until switched on. Everything the package asks works in UTC. Time zones need a library, so the package file stays until the owner has answered.

### In short {#p4e-062-summary}

- **Six dialects**, always named and never guessed: POSIX, Linux (cronie), Kubernetes, GitHub Actions, Azure Pipelines and Quartz.
- **In the file**: what a schedule says stands after the end of its line, or why its scheduler refuses it. Known are workflows, CronJobs, Azure pipelines and crontabs.
- **In a window**: the explanation, what is easily missed, the next ten runs from any date, five earlier ones, and every schedule of the file. A changed schedule goes back after a review. [Guide](../guides/cron-studio.md).
- **Checked against the schedulers' own code**, not against a description of it.

### What was asked and what shows it {#p4e-062-evidence}

| Asked | Shown by |
|---|---|
| Each dialect as its scheduler reads it | `tests/runs.txt`: answers of robfig/cron 3.0.1, cronie 1.7.1, NCrontab 3.4.0 and Quartz 2.5.1 for Java |
| Invalid schedules, with the place and the reason | the tests of `ide-cron`; `a_schedule_is_explained_changed_and_put_back` |
| Both day fields: one of them or both | the same answers, and a note in the window |
| Clock changes | the answers for New York in March and November 2027, by robfig and Quartz. The window cannot show a zone yet |
| Leap days and schedules that never run | `silence_has_a_reason`, 50 years at most |
| Found in files, put back with YAML's quotes | `tests/cron_studio.rs` of the core |
| Off is dead | the same tests; no view, command, note or list is left |

`tools/cron/compare.sh` makes such answers anew. A set of 30,147 schedules gave 523 differences, all of kinds that were chosen or are faults of the other side:

- a number out of range or a range that runs backwards, which cronie accepts and Sorite refuses with a reason;
- the year 1969 in Quartz, and `*/0` in NCrontab;
- day fields that start with `*/`: `cronnext` answers otherwise than cronie's own `crond`, whose source asks for both fields. Sorite follows `crond`;
- `W` in Quartz for Java, which leaves out the runs for which the weekday comes after the named day, against its documentation. Sorite lists them and says so.

GitHub publishes no code for its schedules. Its rules come from [its documentation](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows#schedule), and the window says where they are silent. POSIX follows the text of the standard.

### Cost {#p4e-062-cost}

Linux, one machine. The first three are an optimised build, the last one a development build:

| | Time |
|---|---|
| Next ten runs of a schedule that runs often | 0.8 µs |
| The same for February 29 | 154 µs |
| The same for one that never runs | 207 µs |
| What the schedules on 64 lines say, each time the editor asks | 0.18 to 0.28 ms, development build |

Files are looked through when their text changes, from the YAML that Sorite has read anyway. Other files cost one look at their name. The window works its runs out once for each text, dialect, date and minute, and only while it is shown. No timer, no program, no network, no language server, no new dependency. The memory and start of the whole program were not measured apart.

### Found on the way {#p4e-062-found}

- **Shared layers may not name a product**, and a test holds them to it. What a CronJob looks like therefore stands in `ide-cron` as data (`places.rs`), and the core follows the keys.
- **An unknown icon name of a view falls back without a word.** Cron Studio's first one did, which only the picture showed. The three windows for AI name one too (`ai`) and show the general icon. Found here, not changed here.

### Sorite's own CLI {#p4e-062-cli}

Session 64. One question: which windows name an icon that the desktop does not know? Four searches, 1.0 s, 2 KiB, no language server. The answer: the three AI windows. What helped: every name in one answer. What was in the way: a search of everything stopped at 32 MiB, before `docs`, `extensions` and the rest, and said so; `extensions` needed a call of its own.

### Decided on the way {#p4e-062-decided}

- **No dialect is guessed.** A selection in another kind of file opens with the one chosen last, and the window names it.
- **The window says "earlier times", not "earlier runs"**: Sorite does not know whether anything ran.
- **Faults of a scheduler are not copied** where its documentation says otherwise; the note tells.
- **The comparison programs are in the repository**, but no test and no CI job downloads them.

### Questions for the owner {#p4e-062-owner}

- May Sorite use the library `jiff` for time zones? It is in the lock file already, because the log output (`env_logger`) uses it, but no code of Sorite does.
- Should Cron Studio be on from the start? The package proposed it.

### Limits {#p4e-062-limits}

- Runs are in UTC only. When a schedule is meant in another zone, the window names that zone and says that it cannot show it.
- Spring, Jenkins' `H` and Dependabot are not known.
- In YAML, a schedule over several lines, with escapes or with `{{ }}` is left out.
- A crontab is known by its name only. The crontabs of `/etc` with a user's name before the command show that name as part of the command.
- The frozen WebView does not have the window.

### Continuous integration {#p4e-062-ci}

The extended run 53182265350 covers it: see [P4E-009](#p4e-009-ci). Its tests passed on Linux and Windows; on macOS they were not run.

## P4E-051: Smart Paste {#p4e-051}

2027-01-01. New bundled extension `sorite.smart-paste`, off until switched on. Complete.

### In short {#p4e-051-summary}

- **Paste Special…** shows each way that fits the place, with a look at the result: escaped for the string at the caret, as a new string, with the indentation there, as the JSON, YAML or TOML of the file, escaped for markup, or as it is. [Guide](../guides/smart-paste.md).
- **An ordinary paste is unchanged.** A setting, off at first, lets it take the indentation of its place.
- **Several carets** each get their own text, in one step for undo.

### What was asked and what shows it {#p4e-051-evidence}

| Asked | Shown by |
|---|---|
| Escaping by the language's own rules, also raw strings | `a_text_is_escaped_as_the_string_at_the_caret_needs_it` (Rust, Python, JavaScript, Java, C#, JSON), `a_new_string_is_written_by_the_language` (with TypeScript and C++), `what_a_string_cannot_hold_is_said` |
| Indentation, tabs and spaces | the tests of `smart_paste.rs` |
| Conversion, with losses | `data_becomes_that_of_the_file_and_losses_are_said` |
| Several carets, one undo | `each_caret_gets_its_own_indentation_in_one_step` |
| Ordinary paste unchanged | `an_ordinary_paste_stays_as_it_was_until_the_setting_is_on` |
| A file that changed meanwhile | `a_changed_file_gets_nothing` |
| Preview, keys, names for a screen reader | `a_text_is_pasted_the_way_that_was_chosen` |
| Off is dead, the clipboard is never shown | `off_leaves_nothing_and_the_clipboard_is_never_shown` |

CRLF: text from the clipboard has always been taken over with the line breaks of the editor, and a file is saved with its own. Smart Paste comes after that step and changes nothing about it.

### Cost {#p4e-051-cost}

Development build, Linux, one machine, one run, in a Rust file of 60,000 lines (`what_it_costs`): 0.17 s until the ways for one line are there, 0.25 s for a text of 1 MiB. Most of that is reading the file to find the string. It runs in the background while the editor goes on.

Off or unused: one comparison for each ordinary paste, no timer, no memory, no program. The text of the clipboard is dropped when the dialog closes. No new dependency and no new crate. The memory and start of the whole program were not measured apart.

### Found on the way {#p4e-051-found}

- **Rust's strings took line breaks as they are** when a text was written into them. That is right for the compiler, but pulls a string of one line over several. Smart Paste writes `\n` there, and checks that the string still means the same.
- **A place without colours yet counts as a string.** In the first moments of a file nothing is known about its strings, and a paste into one must not change. The test found it.

### Sorite's own CLI {#p4e-051-cli}

Session 65. One question: does every paste into the editor take the same way, so that the setting holds for all of them? Four searches, 0.5 s, 13 KiB, no language server. The answer is yes: the keys, the menu and the middle mouse button of Linux all end in one action of the editor. What helped: every place of a name at once, for one folder at a time. What was in the way: names of tests among the answers, which cannot be left out.

### Decided on the way {#p4e-051-decided}

- **Every string is read again** with the text in it before the way is offered. That also covers places such as the middle of an escape or of a `${…}`.
- **Reuse only**: strings by the languages' own literals (ADR 0096), data by Data Tools, steps of indentation by the editor's own detection. Data Tools need not be on.
- **Ctrl+Shift+V** in the editor. The terminal keeps it for its own paste.
- **No step for other extensions.** The plan named a shared step before text is pasted (G-P). One user does not need one, so none was made.

### CI {#p4e-051-ci}

On `5fc55b5b`, which also has [Scratchpad](#p4e-044) and [Clipboard History](#p4e-043). The push run [53195246739](https://github.com/rowan-smith/Sorite/actions/runs/53195246739) passed. In the extended run [53195301646](https://github.com/rowan-smith/Sorite/actions/runs/53195301646) everything that ran passed on Linux and macOS, except that the macOS job of the extension host was cancelled and is not verified. Two tests failed on Windows:

- **`nothing_is_written_down_and_off_forgets_it` (Clipboard History): the test.** It read every file that Sorite had written while Sorite still held the folder by a locked file, which Windows lets nobody read. The test now lets go of Sorite first, and still reads every file.
- **`an_agents_build_is_approved_from_the_agents_window`: unresolved, for the second time** ([the first](#p4e-041-ci)). The build was running after 15 s and had printed nothing, not even the name of the package that it compiles. In the same run, tests with one such build and four of them at a time ended about 21 s after their start, so a slow machine would explain it, but that is no proof. The limit stays. After a failure the test now waits up to a minute more and prints when the build ended, and still fails.

### Questions for the owner {#p4e-051-owner}

- Should Smart Paste be on from the start? The package proposed it. It adds one command and one key, and changes no ordinary paste.

### Limits {#p4e-051-limits}

- XML is escaped, not converted.
- Strings of SQL, Go, shell and other languages without a reader of literals are not known.
- In a file with a syntax error near the caret the string may not be found; the ways for strings are missing then.
- The frozen WebView does not have the dialog.

## P4E-044: Scratchpad {#p4e-044}

2027-01-01. New bundled extension `sorite.scratchpad`, off until switched on. Complete, without running SQL or code.

### In short {#p4e-044-summary}

- **New Scratch…** makes a text in any language Sorite knows: for the open folder, for every folder, or without a file. **New Scratch from Selection** takes the selected text. [Guide](../guides/scratchpads.md).
- **It saves itself** a second after the last change, as it was written.
- **A window** lists the scratches, finds them by name or text, and renames, pins and deletes them. A deleted one can be brought back for 14 days.

### What was asked and what shows it {#p4e-044-evidence}

| Asked | Shown by |
|---|---|
| Named and temporary texts with languages | `another_name_can_be_another_language`, `a_text_that_is_not_kept_has_no_file`, `a_selection_becomes_a_scratch_in_its_language` |
| For a folder or for all | `the_list_says_where_each_is_and_what_it_says` |
| Nothing typed is lost | `a_scratch_saves_itself_as_it_was_written`, `someone_who_never_stops_writing_is_saved_too`, `closing_saves_first_and_never_asks` |
| Another window changed the same scratch | `closing_saves_first_and_never_asks`: nothing is written over |
| Not in the project, no language server, not shared with a model | `a_scratch_is_not_part_of_the_project`, also in a trusted folder whose files may be shared |
| HTTP requests by the existing client | `requests_can_be_written_in_a_scratch` |
| Deleting without losing | `a_deleted_scratch_can_be_brought_back`, `what_was_deleted_long_ago_goes_and_nothing_else` |
| Off is dead, and keeps everything | `switched_off_it_saves_and_leaves_everything_there` |
| The window, keys, names for a screen reader | `a_scratch_is_made_listed_renamed_and_brought_back` |

Recovery after a crash is the one of every document and was not tested apart for scratches.

### Cost {#p4e-044-cost}

Development build, Linux, one machine, one run (`what_it_costs`): a job lists 2,000 scratches in 39 ms; asking for it takes the window 0.07 ms. One unsaved scratch and the rest of the session's turn take 0.03 ms together.

Off: nothing. On and unused: one comparison in each turn, no timer, no folder is read or made. The list and the beginnings of the texts (64 KiB of each, 16 MiB in all) are in memory only while the window is shown. No new dependency and no new crate. The memory and start of the whole program were not measured apart.

### Sorite's own CLI {#p4e-044-cli}

Session 66. One question: where does Sorite show the person the folder of a file that is outside the open ones? Three searches, 0.2 s, 1 KiB, no language server. It named the line of places above the editor and the group of open files, which now say **Scratchpads**, and two others that are right as they are. What helped: short answers from one folder each. What was in the way: nothing for this question.

### Decided on the way {#p4e-044-decided}

- **A scratch is a file**, not a record in a store of its own. Saving, conflicts, recovery, tabs after a restart and Save As are then those of every file, and the person can reach the texts without Sorite.
- **Outside the open folders** already means what the package asks for: no index, no version control, no language server, no sharing. No new rule was needed.
- **Saving by itself does not tidy.** An EditorConfig rule that removes blanks would change a line while it is written. Ctrl+S tidies as always.
- **No private scope of its own.** The package named workspace, global and private. All are private to the account; **Not Kept** has no file at all.

### Questions for the owner {#p4e-044-owner}

- Should Scratchpad be on from the start? The package proposed it. It adds one window and three commands.

### Limits {#p4e-044-limits}

- SQL is not run: connections to databases are gated (P4-028, P4-029). Code is not run from a scratch either.
- No completion, problems or formatting that need a language server.
- In a folder that holds Sorite's own settings, such as the home folder, scratches are files of that folder.
- Scratches are not encrypted.
- The frozen WebView does not have the window.

## P4E-043: Clipboard History {#p4e-043}

2027-01-01. New bundled extension `sorite.clipboard-history`, off until switched on, as the package asks. Complete.

### In short {#p4e-043-summary}

- **Paste from History…** lists what was copied or cut in Sorite's editors, finds it by its text and pastes it again. [Guide](../guides/clipboard-history.md).
- **In memory only**, at most 50 texts and 4 MiB. Nothing watches the system's clipboard.
- **Texts that look like secrets are not kept**, nor those from files that hold some or that the person names.

### What was asked and what shows it {#p4e-043-evidence}

| Asked | Shown by |
|---|---|
| A bounded list, nothing twice, pinned texts | `the_newest_is_first_and_nothing_is_there_twice`, `the_oldest_go_and_the_pinned_stay`, `its_memory_has_a_bound_also_when_all_is_pinned` |
| No capture of secrets, exclusions | `secrets_are_not_kept` |
| Nothing written down; off forgets it | `nothing_is_written_down_and_off_forgets_it` looks for the text in every file after the end of the session |
| Search, preview, hidden texts, clearing, one undo, names for a screen reader | `a_text_copied_before_is_pasted_again` |

Large or other contents: an editor copies only text. A text of more than 256 KiB is copied as always and not listed.

### Cost {#p4e-043-cost}

Development build, Linux, one machine, one run (`what_it_costs`): keeping a copy takes 0.1 ms for a line, 5.5 ms for 64 KiB and 22 ms for 256 KiB, nearly all of it to look for secrets. A limit of 1 MiB took 84 ms in the window's own thread, so the limit is 256 KiB. Off: one comparison for each copy. No timer, no program, no new dependency and no new crate. The memory and start of the whole program were not measured apart.

### Sorite's own CLI {#p4e-043-cli}

Session 67. One question: how many places put a text on the clipboard, and which of them are editors? Three searches, 0.5 s, 3 KiB, no language server. 21 places, one of them the editor: both its keys and its menu go through it, so one line there is enough and the terminal is never read. What helped: the whole list at once. What was in the way: one file over 256 KiB was not searched, which the answer said; it holds tests.

### Decided on the way {#p4e-043-decided}

- **Left out, not masked.** The package called detection advisory. A list that shows a masked secret still holds it, so it is not kept at all.
- **The same rules as for AI.** What counts as a secret or its file is decided by the code that guards model context and logs, not by a second list.
- **A dialog, no window.** It is needed for a moment and has no state worth a place on screen.

### Limits {#p4e-043-limits}

- Keeping the list after a restart, and copies from other programs, are not part of the approved plan and were not made.
- A secret of an unknown form is kept in memory until it is removed or the program ends.
- A whole line that was copied without a selection is pasted at the caret, not above the line.
- The frozen WebView does not have the dialog.

## P4E-029: Gitignore Generator {#p4e-029}

2027-01-01. New bundled extension `sorite.gitignore`, off until switched on. `.gitignore` is complete; the other files the package names are a question for the owner.

### In short {#p4e-029-summary}

- **Generate .gitignore…** chooses from 26 templates by the names of the files, for the folder or for a project below it, adds only what is missing and goes through the review. [Guide](../guides/gitignore.md).
- **What the rules hide is said before they are added**: files that Git shows now, and files that stay because they are in the repository.
- **Test Ignore Rules…** says for any path which rule decides, also with a `.gitignore` that is not saved yet.

### What was asked and what shows it {#p4e-029-evidence}

| Asked | Shown by |
|---|---|
| Templates by what the project uses, offline, with their sources | `a_projects_files_ask_for_templates`, `the_files_say_which_templates_and_places`, `the_catalogue_is_sound` |
| No rules for secrets or other files without being asked | the same: the template for `.env` is never suggested |
| Comments, order, negation, escapes and line ends stay; only the same rule counts as there | `what_is_there_stays_and_is_not_repeated`, `a_rule_that_was_taken_back_is_left_out`, `what_is_taken_back_in_follows_what_hides_it`, `a_files_own_lines_and_line_ends_stay` |
| Root and nested files | `the_files_say_which_templates_and_places` |
| What changes, review and undo; Git's state is not touched | `what_rules_would_hide_is_said_before_they_are_added` compares with `git status` before and after; `an_open_file_is_added_to_as_it_is_and_undone_at_once` |
| Tracked, ignored, neither; nested rules, precedence | `paths_are_tested_with_the_rules_as_they_are_edited`, and as before `ignore_explanations_match_git_check_ignore` |
| Rules that are not written yet decide as Git would | `supposed_rules_decide_as_git_would_with_them` compares with `git check-ignore` |
| Honest without Git | `outside_a_repository_it_does_not_guess` |
| Off leaves nothing | `off_it_has_no_commands_and_keeps_nothing` |
| The dialogs, names for a screen reader | `ignore_rules_are_chosen_reviewed_and_tested` |

The templates were also held against what tools leave behind. On Linux, one small project each was built or checked with Cargo, .NET, Python (`venv`, setuptools, pytest, mypy, Ruff), Go, TypeScript with npm, Gradle, Maven, CMake and GCC. With the eleven templates for them, Git showed the 23 files that were written by hand or belong in the repository (lock files), and none of the 143 others. The templates for Next.js, Vite, PHP, Ruby, Swift, Dart, Terraform, the editors and the systems follow the documents they name and were not run.

### Cost {#p4e-029-cost}

Nothing runs until a command is called. In a repository of 20,001 files, in a development build on the Linux virtual machine: finding the places when the dialog opens 36 ms, once; choosing suggestions for a folder 56 ms, once for each folder; making the new text 1.4 ms for each change. What the rules would hide is worked out away from the window, 161 ms. A release build was not measured. Nothing is kept after the dialog closes.

### Found on the way {#p4e-029-found}

- **The Project window listed a file twice** when two projects share a folder, such as a `package.json` beside a `.csproj`, or when a folder with a project was opened below another project. Both rows had one identity, so they were selected together, and a screen reader had two rows with one id. The test of the new dialogs hit it: egui marks such a clash in development builds. It has been so since the window shows projects, and the guide even said that an inner project is listed twice. Now a file is listed once, with the nearest project, and the second project of a folder says where its files are (`a_file_is_listed_once_whatever_projects_share_its_folder`).

### Sorite's own CLI {#p4e-029-cli}

Session 68. One question: who besides Git answers for a rule file that is not written yet, and who reads the shared list of files? Four searches, 0.8 s, 2 KiB, no language server. Only Git answers it; every other provider has the contract's default, which is no answer, so the dialogs must and do say that they cannot tell. Three older features use the list and were not touched by sharing it. What was in the way: as before, new files that are not in Git yet are missing from the copy that is searched, so the callers in this package's own file were not listed.

### Decided on the way {#p4e-029-decided}

- **Git's rules stay in the Git extension.** The version control contract is 1.4: a provider can answer as if a rule file had another text (`IgnoreRules::supposing`). There is no second matcher, and a provider that cannot do it says nothing.
- **Written for Sorite, not copied.** The well-known collection [github/gitignore](https://github.com/github/gitignore) is free to use (CC0), but has many rules that could hide sources. Each template here has only what its tool writes, and names the document that says so.
- **No guess at equal rules.** `/target` and `target/` both stay.
- **The opposite of a rule in the file wins.** A rule at the end would otherwise undo it silently.

### Questions for the owner {#p4e-029-owner}

1. On or off by default. The package proposes on. It costs nothing until its command is run.
2. The other files. `.dockerignore`, `.gitattributes` and `.editorconfig` have other rules each. Proposed: none now; `.dockerignore` with the container files when that is next worked on.

### CI {#p4e-029-ci}

The extended run [53209757512](https://github.com/rowan-smith/Sorite/actions/runs/53209757512) on `345120d1` covers this package. See [its results](#p4e-038-ci).

### Limits {#p4e-029-limits}

- Only files that Sorite lists are looked at. Folders left out of searches are not.
- A file that a template takes back in, and that was hidden before, is not named.
- A tested path that matches several rules names the one that decides, not those it overrules.
- The frozen WebView does not have the dialogs.

## P4E-037: Image Inspector {#p4e-037}

2027-01-01. New bundled extension `sorite.image-inspector`, off until switched on. PNG, BMP, icons and SVG are drawn. JPEG, GIF and WebP say what they are, but are not drawn: that needs a library, which is the owner's decision.

### In short {#p4e-037-summary}

- **An image opens as a picture** in a tab, with its size, colours, transparency, density, animation and metadata. Zoom, move, change what lies under the clear parts, read a pixel. [Guide](../guides/image-inspector.md).
- **Two images are compared**: what differs in their facts, both pictures side by side, and which pixels differ.
- **Places and persons are not shown unasked.** The place a photo was taken, its author and serial numbers are counted, and listed only when that part is opened. Copying the details leaves them out.

### What was asked and what shows it {#p4e-037-evidence}

| Asked | Shown by |
|---|---|
| Size, format, bytes, transparency, EXIF and colour profile | `a_photo_says_what_it_is_and_keeps_where_it_was_taken_apart`, `a_png_has_its_texts_and_its_pixels`, `webp_has_its_size_kind_and_metadata`, `bitmaps_and_icons_are_drawn` |
| Animations: number of frames, time, repeats | `animations_say_their_frames_time_and_repeats` |
| Correct pixels | `every_kind_of_png_is_drawn_as_the_png_crate_reads_it` (360 random files), `made_smaller_each_pixel_is_the_mean_of_those_it_stands_for`, and [the comparison below](#p4e-037-pillow) |
| Zoom, grounds, copying the facts | `zoom_goes_in_steps_and_fits`, `a_picture_cannot_be_moved_out_of_sight`, `what_is_seen_is_said` |
| Compared side by side, pixels and facts | `two_pictures_are_compared_pixel_by_pixel`, `a_group_stands_for_what_is_in_it`, `an_image_opens_as_a_picture_and_is_compared` |
| Limits on pixels, memory, time and metadata | `a_small_file_cannot_claim_much_memory_or_time` |
| Damaged and cut files | `damaged_files_are_said_to_be_and_end_nothing` |
| SVG without scripts, other files or addresses | `an_svg_file_is_checked_before_it_is_drawn` |
| No pixels kept when nobody looks, none of an older content | `pixels_are_kept_only_while_someone_looks`, `a_changed_file_shows_no_pixels_of_another` |
| Off leaves nothing | `an_image_opens_as_a_picture_while_the_extension_is_on` |

Not done: a preview of an animation's frames, writing a copy without the private metadata, and going from an image to the code that uses it. The first needs the library, the second is export, which the package names without saying what it should write, and no provider answers the third.

### Against another reader {#p4e-037-pillow}

`tests/compare.py` makes random images with Pillow: PNG of every colour type and depth, interlaced and not, and BMP. Sorite's reader gave the same value for every channel of every pixel of all 680.

### Cost {#p4e-037-cost}

Linux virtual machine. Release build of the reader alone:

| File | Facts | Drawing | Comparing the pixels |
|---|---|---|---|
| PNG, 256 by 256 | 0.13 ms | 1.0 ms | 0.2 ms |
| PNG, 6000 by 4000, 35 MiB | 2.5 ms | 691 ms, made half as large | 17 ms |

The program that did this for the large file took at most 72 MiB, with the file itself. In a development build the same drawing takes 6.3 s, which is not far from the 10 s that one call may take. It runs away from the window and ends when the tab is closed. A tab on screen keeps its pixels, at most 32 MiB for each picture, and lets go of them when it is no longer in front.

Off, there is no command, no reader and no work. On, nothing runs until an image is opened.

### Found on the way {#p4e-037-found}

- **Extensions that were off had their inspectors back after a restart.** A session began with the inspectors of every bundled extension, until something about any extension changed. With Java switched off, a JAR was still read by the Java extension's inspector. It has been so since inspectors follow their extensions (EM-008). The tests of inspected files caught it, because an extension that is off by default was suddenly active. Now they follow the settings from the start (`what_is_off_in_the_settings_has_no_inspectors_from_the_start`).
- **Two window tests did not wait for the file they had opened**, which is read in the background: `bookmarks_are_named_followed_and_listed` failed once on a busy machine, and the other had the same two lines. They now wait until the document is there. The checks are unchanged.

### Sorite's own CLI {#p4e-037-cli}

Session 69. One question: what else follows an extension that is off only after a change, and not from the start? Four searches, 0.8 s, 2 KiB, no language server. It showed that the tools of switched-off extensions are let go of from the start as well, through the version control providers, and that the inspectors have one caller, which was the fault. What was in the way: a search of an agent leaves out files over 256 KiB. That was `session.rs`, the very file where a session starts. The answer says that one file was not searched, but not which. I had to read that one without Sorite.

### Decided on the way {#p4e-037-decided}

- **An image is an inspected file**, like a JAR or a program. Opening, limits, cancelling, comparing, the tab and the filter are those that exist. The inspector contract is 1.1: an inspection can list pictures, and a provider can draw one.
- **Pixels are not stored with the inspection.** They are large, so they are made for the size that is asked for and dropped when nobody looks.
- **Own readers for PNG, BMP and icons, none for JPEG, GIF and WebP.** The first are simple formats over a library that Sorite has (`flate2`). The others are not, and a reader of our own would be a risk without a gain.
- **An SVG stays text.** People edit it. It is drawn by the code that draws icons, which refuses scripts, other files and addresses.
- **Nothing is turned or recoloured.** The picture is what is stored. The metadata say how a photo should be turned, and name its colour profile.

### Questions for the owner {#p4e-037-owner}

1. On or off by default. The package proposes on. It then opens images as pictures, which is a visible change; it costs nothing until then.
2. The library for JPEG, GIF and WebP. Asked on its own card.
3. Metadata: is it right that places and persons are only counted until they are opened?
4. Comparing: are facts, side by side and the marked difference enough? An overlay with a slider is not there.

### CI {#p4e-037-ci}

The extended run [53209757512](https://github.com/rowan-smith/Sorite/actions/runs/53209757512) on `345120d1` covers this package. See [its results](#p4e-038-ci).

### Limits {#p4e-037-limits}

- An SVG is drawn only when it uses what an icon pack may use, up to 64 KiB.
- Two pictures of different sizes are not compared by their pixels.
- Images outside the open folders are not opened.
- The frozen WebView does not draw pictures.

## P4E-038: Font Inspector {#p4e-038}

2027-01-01. New bundled extension `sorite.font-inspector`, off until switched on. TTF, OTF, collections and WOFF are read and drawn. WOFF2 only says that it is one: it is packed with Brotli, which needs a library and with it the owner's decision.

### In short {#p4e-038-summary}

- **A font opens in a tab** with your own text in six sizes, sliders for its axes, its named styles, and its features to switch on and off. [Guide](../guides/font-inspector.md).
- **What it lacks is named.** The line under the text lists the missing characters, and the drawing shows them as the boxes of that font. No other font steps in. A selection in the editor can be shown in the font.
- **Every character** is in a table, by script, and is found by typing it or its code.
- **Two fonts are compared**: the text in both, what differs in their facts, and which characters only one has.

### What was asked and what shows it {#p4e-038-evidence}

| Asked | Shown by |
|---|---|
| Names, family, weight, style, metrics | `a_font_says_what_it_is_and_has`, and [the comparison below](#p4e-038-fonttools) |
| Variable axes | `a_variable_font_has_axes_and_named_styles`, `features_and_axes_change_what_is_drawn` |
| TTF, OTF and web fonts | `a_collection_has_several_and_woff_is_unpacked`, `text_is_drawn_with_the_font_and_no_other` |
| Characters and how much of Unicode | `characters_are_counted_by_script`, `characters_are_found_by_place_and_by_code` |
| Sample text and sizes | `lines_break_and_drawings_have_a_largest_size`, `a_font_is_tried_searched_and_compared` |
| Comparing fonts | `what_one_font_has_and_another_lacks`, `a_font_is_tried_searched_and_compared` |
| Missing characters in selected text | `missing_characters_are_named_once`, `a_font_is_tried_searched_and_compared` |
| Damaged fonts, limits | `damaged_fonts_end_nothing`, `a_damaged_font_ends_nothing` (1,200 damaged fonts set and drawn), `a_small_file_cannot_claim_much_memory_or_time`, `what_cannot_be_drawn_is_said` |
| Nothing kept when nobody looks | `the_file_to_draw_with_is_kept_only_while_someone_looks`, `a_thread_draws_what_is_wanted_last` |
| Off leaves nothing | `a_font_opens_while_the_extension_is_on` |

Coverage and shaping are told apart: the line under the text speaks of characters only, and the guide says that the drawing has to be looked at as well.

### Against another reader {#p4e-038-fonttools}

`tests/compare.py` has fontTools read every font of a machine. For all 158 fonts of this one, Sorite had the same weight, units, axes, features and characters, and the same numbers of glyphs and styles. Names and heights are held against the small fonts of the tests only.

### Cost {#p4e-038-cost}

Linux virtual machine, release build of the parts alone:

| File | Facts | The text in six sizes, twice as fine | 222 characters |
|---|---|---|---|
| Inter, 590 KiB | 0.2 ms | 4.5 ms | 2.8 ms |
| Inter Variable, 859 KiB | 0.2 ms | 5.1 ms | 2.7 ms |
| IPA Gothic, 6.0 MiB, 11,462 characters | 0.3 ms | 5.6 ms | 2.3 ms |

Reading and drawing run away from the window. Of the table, only the rows in sight are drawn. Each font in sight has one thread, which ends with the tab or when another tab comes to the front, and the file is let go of then.

Off, there is no command, no reader and no work. On, nothing runs until a font is opened.

### Sorite's own CLI {#p4e-038-cli}

Session 70. One question: is there a shared worker that could draw the fonts, so that no new kind of thread is needed? Four searches, 0.6 s, 15 KiB, no language server. It listed the threads, the waiting places and the places that catch a panic. The shared pool (`pool.rs`) catches panics as well, but it has few places for everyone, and a font that never ends would keep one of them. So each font in sight has its own thread. What was in the way: I asked for a tool to read a file by a name that does not exist. The answer said so and named no other. The search was enough.

### Decided on the way {#p4e-038-decided}

- **A font is an inspected file**, like an image. The inspector contract is 1.2: an inspection can list fonts, and a provider gives one of them as a plain file.
- **Our own reader for the tables, the editor's text engine for the drawing.** The reader only looks up names, numbers and ranges, and needs no new library. Drawing is the same code as the editor's text, so what it shows is what Sorite would show.
- **The font is not installed**, and the editor's own fonts do not see it.
- **Features that a script needs are not offered as switches.** Without them the text would be wrong, not different.
- **The settings of a font stay with its tab.** In a comparison the other font is shown as its own tab has it.

### Questions for the owner {#p4e-038-owner}

1. On or off by default. The package proposes on. It then opens fonts in this tab, which is a visible change; it costs nothing until then.
2. WOFF2. It is the usual format on the web. Reading it needs a Brotli library. May one be added?

### CI {#p4e-038-ci}

The extended run [53209757512](https://github.com/rowan-smith/Sorite/actions/runs/53209757512) on `345120d1` covers P4E-029, P4E-037 and P4E-038. Everything passed on Linux. On Windows two tests failed. The macOS job for the Rust tests was cancelled after 23 minutes and left no log, so **on macOS these three packages are not verified**.

- **`a_font_is_tried_searched_and_compared`: the test looked too early.** It waited until every font that is being drawn was done, and overlooked a second font whose file was still being read. With reading made 400 ms slower on Linux it failed at the same line with the same message. Its wait now includes a font that is still being read, and with the same delay it passes. Font Inspector itself is unchanged.
- **`an_agents_build_is_approved_from_the_agents_window`: still open, but better known.** It is the test of [P4E-041](#p4e-041-ci). This time the log shows that the build was compiling when the 15 s were over, and that it ended 8 s later. So it was slow and did not stand still. About 360 other tests ran on the same machine at that time. That they are the reason is likely and not shown. The limit stays. In run 53234740764 it was slow once more: the build ended 21 s after the limit. Since then CI runs this test by itself after the others, with the same limit. The next run shows whether the other tests were the reason.

### Limits {#p4e-038-limits}

- WOFF2 files are not read beyond their kind and size.
- Coloured fonts are shown in colour only where the text engine can draw their format.
- Glyphs without a character are counted, but not listed.
- Fonts that are installed on the computer are not listed, only files in open folders.
- Other systems may draw the same font a little differently. Windows and macOS were not looked at.
- The frozen WebView does not show fonts.

## P4E-039: Project and File Templates {#p4e-039}

2027-01-01. New bundled extension `sorite.scaffolding`, off until switched on. Twenty templates for C#, Java, TypeScript, JavaScript, Python, Rust, C and C++. React, Minecraft and other frameworks come with their own packages, through the same contract.

### In short {#p4e-039-summary}

- **New files** from a template that asks a few questions. The namespace, the package and the test framework are suggested from the project, and the reason is beside each. [Guide](../guides/file-templates.md).
- **New projects** ask their questions in the same dialog: Maven, .NET, Node.js, Python, CMake.
- **Your own templates** begin as a file you like. Each is one text file to keep, change and give to others.
- **Nothing is written before it is seen**, nothing is replaced, and one Undo takes everything back.

### What was asked and what shows it {#p4e-039-evidence}

| Asked | Shown by |
|---|---|
| One form for files and projects, with versions, parameters and licence | `a_wrong_template_says_what_is_wrong`, `answers_fill_paths_and_text_and_choose_files`, `answers_that_do_not_fit_are_refused` |
| Namespace and package | `a_namespace_comes_from_the_project`, `a_package_comes_from_the_folder_or_a_file_beside`, `a_type_gets_the_namespace_of_its_folder_and_can_be_undone` |
| Test framework of the project, or a question | `test_frameworks_are_those_the_project_uses`, `a_test_uses_the_framework_of_the_project_or_asks` |
| Names as the project writes them | `files_are_named_as_most_beside_them`, `names_are_spelled_as_each_language_does` |
| Reviewed change, no overwriting, undo | `nothing_leaves_the_project_and_nothing_is_replaced`, `folders_are_made_with_the_files_and_removed_again`, `undoing_the_text_of_a_change_undoes_its_files` |
| Links and paths that lead out | `a_link_out_of_the_project_is_not_followed` |
| Unsaved text counts | `an_unsaved_file_is_read_as_it_is_in_the_editor` |
| Own templates, import, sharing | `ones_own_templates_are_files_that_others_can_read`, `a_file_becomes_a_template_that_makes_it_again`, `a_wrong_file_says_where`, `the_template_of_the_guide_is_one` |
| The window | `files_are_made_from_templates_that_know_the_folder` |
| Off leaves nothing | `off_it_leaves_new_project_as_it_was` |

### With the real tools {#p4e-039-tools}

`tools/templates/verify.py` fills every template with every answer, puts the files into small projects, and builds and tests them. On the Linux virtual machine nothing failed: 73 checks for C and C++, Rust, Python, C# and Java, and a run of its own for TypeScript and JavaScript. The xUnit, NUnit and MSTest templates each ran their one test.

Not run there:

- a Maven project for Java 25 (the machine has 21)
- a package for Python 3.14 (it has 3.13)
- Jest with TypeScript, which needs a transformer that the project chooses

No CI job runs this script, because it downloads packages.

### Cost {#p4e-039-cost}

Debug build on the Linux virtual machine, in a folder of 5,000 C# files, 21 rounds each:

| Step | Median | Longest |
|---|---|---|
| List the templates for the folder | 4.4 ms | 4.6 ms |
| Suggest the answers | 8.2 ms | 8.3 ms |
| Preview after a letter | 0.2 ms | 0.3 ms |
| Switch the extension off and on | 10.4 ms | 13.0 ms |

Off, the templates are not read, and there is no command. On, 20 KB of templates are read once and kept. Nothing runs or watches until the dialog opens, and no build tool or language server is asked. The memory of a whole window was not measured apart.

### Sorite's own CLI {#p4e-039-cli}

Session 71. The dialog says that Undo takes the files back. Is that so for the folders that are made with them? 19 calls, 1.5 s, 23 KiB, no language server.

**It was not so, and not only for templates.** **Undo Last Multi-File Change** took back the text of a change alone. Folders stayed, and a file that was moved or renamed with the change was not moved back. The history of file operations could undo both, but not while a new file was still unsaved. Now `Ide::undo_change` undoes both in one step, or nothing when one of the documents has newer edits. File operations cannot be redone, so such a change is no longer offered for redo.

Three calls were refused because of me: I guessed the names of two arguments and gave an empty folder. Each answer said what was wrong. What helped was the search for callers: it showed that the window calls only the undo for text.

### Decided on the way {#p4e-039-decided}

- **A template is data.** It has questions, conditions and spellings, and no code, so one from a stranger can only make text. A template with scripts would need the approvals of executable extensions.
- **Sorite's own generators stay.** `cargo new` and `dotnet new` do what they did. The templates do not replace them.
- **A suggestion has evidence or is not made.** Where only a build could know the namespace, the field stays as it is.
- **Files open unsaved, folders are made at once**, because a file needs its folder to be saved.
- **The files of Sorite's templates are under CC0-1.0**, so that they can go into any project. Sorite's own licence stays as it is.

### Questions for the owner {#p4e-039-owner}

1. On or off by default. Recommended: on. It costs nothing until the dialog is opened, and New Project then has more to offer.
2. CC0-1.0 for the text that the templates make. Recommended: yes.

### Limits {#p4e-039-limits}

- Sorite does not look whether the tools a project needs are installed. The dialog names them.
- Gradle projects are not offered, because a wrapper is a program that would have to be fetched.
- Suggestions read project files as text. Values that come from imported build files are not seen.
- Windows and macOS were not looked at by eye.
- The frozen WebView has no window for templates.

### CI {#p4e-039-ci}

The push run [53215270214](https://github.com/rowan-smith/Sorite/actions/runs/53215270214) on `04a332bb` passed. The extended run [53222996923](https://github.com/rowan-smith/Sorite/actions/runs/53222996923) on `a9622440` covers P4E-039 and P4E-017. Two tests of this package failed on Windows, for one reason, **a defect of the product**: Git on Windows checks templates out with `\r\n`, and the line ends went into the new file, so that a file from a built-in template had other line ends there than elsewhere. A template's files now have `\n`, however the template was saved. `line_ends_of_the_template_do_not_reach_the_file` reads every built-in template both ways. The other results are [below](#p4e-017-ci).

## P4E-017: OpenAPI {#p4e-017}

2027-01-02. New bundled extension `sorite.openapi`, off until switched on. **This package stops for the owner's acceptance.** Code generation, files of test examples and mock servers are not built: each waits for a [decision](#p4e-017-owner).

### In short {#p4e-017-summary}

- **OpenAPI 3.0, 3.1 and 3.2** are checked by their own schemas, in JSON and YAML. This part is in Sorite itself and needs no extension.
- **The API Explorer** shows what an API offers, writes a request for the HTTP client, and checks an answer. [Guide](../guides/openapi.md).
- **Two versions** are compared, with what breaks, why, and where both stand.
- **Names** are followed, found, renamed and completed across files.
- **Code and description** are put side by side, with the endpoints that framework support finds.
- **Nothing is sent or fetched** by it.

### Versions {#p4e-017-versions}

| | 3.0 | 3.1 | 3.2 | Swagger 2.0 |
|---|---|---|---|---|
| Structure checked | Yes | Yes | Yes | No |
| Schemas in the document checked | By the 3.0 schema | As JSON Schema 2020-12 | As JSON Schema 2020-12 | No |
| Explorer, requests, comparison, rename | Yes | Yes | Yes | No |
| Webhooks | Not in 3.0 | Yes | Yes | No |
| `query` method, own methods, whole query string | Not in 3.0 | Not in 3.1 | Yes | No |
| Another `jsonSchemaDialect` | Not in 3.0 | The schemas are not checked | The schemas are not checked | No |

Against the published cases, which are downloaded by hand (`crates/ide-schemas/tests/standards.rs`):

- All 117 documents of the OpenAPI Initiative are judged as their authors do, but for 4 whose rules are newer than the published schemas.
- 1,593 of 2,125 cases of the JSON Schema 2020-12 suite pass. Missing are mainly `format`, `$id` inside a schema, equal lists and objects in `uniqueItems`, and `1.0` as a whole number. These gaps leave a mistake unreported or report one too many, so Sorite's check does not replace the one of a build.
- An independent validator, `@hyperjump/json-schema`, agreed on the documents that were compared.

### What was asked and what shows it {#p4e-017-evidence}

| Asked | Shown by |
|---|---|
| Schema by the declared version | `openapi_documents_are_checked_by_their_declared_version` |
| References, navigation, rename in several files | `references_are_followed_found_and_renamed_across_files`, `a_name_is_found_and_renamed_in_every_file` |
| Mistakes that a schema does not see | `mistakes_that_a_schema_does_not_see_are_told`, `a_sound_document_has_no_mistakes` |
| Completion | `a_reference_is_completed_with_what_fits` |
| Explorer | `the_api_explorer_shows_a_description_and_what_changed`, `rows_follow_the_tags_and_the_filter`, `details_say_what_is_sent_and_end_at_a_schema_within_itself` |
| Requests, never sent by themselves, without secrets | `a_request_is_written_sent_by_the_person_and_its_answer_checked`, `a_request_holds_no_secret_and_says_what_is_missing` |
| A document cannot add lines to a request | `a_document_cannot_write_lines_of_its_own_into_a_request` |
| Comparison with a file and a revision | `the_explorer_follows_the_text_and_compares_with_a_revision_and_a_file`, which also gives the name of an option as a revision |
| What breaks, with the reason | `what_is_sent_and_what_is_received_are_judged_apart`, `operations_parameters_answers_and_sign_in_are_compared`, `a_webhook_goes_the_other_way`, `the_same_description_has_no_changes` |
| Unknown is not different | `what_one_side_does_not_know_is_no_change` |
| Code beside the description | `endpoints_in_code_are_put_beside_the_operations`, `paths_of_code_are_found_by_their_shape` |
| Hostile documents | `a_hostile_document_reaches_nothing_and_ends`: an address, a path out of the folder, a link out of it, a system file and a text file are all refused, and a server that counts sees no call. A YAML bomb and 5,000 levels end. Also `deep_wide_and_circular_documents_end` |
| Off leaves nothing, and HTTP and frameworks go on | `mistakes_are_problems_and_go_with_the_extension`, the window test, and the unchanged tests of both |

**Accessibility.** The tests of the window find every row, button, field and message by its role and name, as a screen reader gets them. The list works with the arrow keys. Effects are written as words and not only coloured. No screen reader was used.

### Cost {#p4e-017-cost}

Debug build on the Linux virtual machine. "Large" is the public description of Stripe, 8.3 MB of JSON with 53 changes made to it.

| | Small, two files | Large |
|---|---|---|
| Open the file and read its structure | 25 ms | 0.7 s |
| Show in the Explorer, first and later | 9 and 4 ms | 0.53 and 0.32 s |
| Compare with another file | 4 ms | 1.2 s |
| Longest wait of the window after an edit | 0.8 ms | 17 ms |
| Memory of the test process, before and after showing | 125 and 127 MB | 192 and 357 MB |

All but the "longest wait" is done in the background. With the extension off no description is read, there is no command and no window, and the references are not looked at. Switching it off took 23 ms with the large file open, and on 6 ms. No process and no language server is started. The memory of a large description is high while the window shows it. Closing the window lets go of it, but how much of it the system gets back was not measured.

**A defect that the measurement found.** Comparing the large description took 19 s. Every operation went through all schemas again, and there nearly every operation leads to nearly every schema. Two named schemas are now compared once, and operations only follow where they lead. The same 62 changes of another trial were found in 0.23 s instead of 18 s, one of them in 14 more operations, which the old limit of depth had missed. `many_operations_that_lead_to_the_same_schemas_are_compared_once` keeps it so.

A file over 8 MiB is not read, as for all structured files. The description of GitHub (14.8 MB) is one: the check of its structure alone takes 0.6 s without limits, and with them it says that it is incomplete.

### Sorite's own CLI {#p4e-017-cli}

Session 72. Where is the closed list of categories repeated, now that it has a new entry? 8 calls, 1.2 s, 5 KiB, no language server.

It found the list a second time, in the schema for extension manifests. Without it, a manifest of this extension would have been completed with an old list. A third place, in the architecture page, was not found by it: the words there are between code marks, and I had searched for them without. Two limits showed again: a search of the whole workspace stops at 32 MiB and says where, and files over 256 KiB are left out and only counted.

### Decided on the way {#p4e-017-decided}

- **One form for what an API offers**, for documents and for code: [ADR 0122](../adr/0122-api-contract.md), proposed. API Studio, ASP.NET Core and the other packages build on it.
- **Checking the structure needs no extension.** 3.0 was there without one, and 3.1 and 3.2 follow.
- **A request is text in a tab.** The person sends it, with the HTTP client and its rules.
- **A name that was not found in code is not called missing.** Addresses that a program puts together cannot be found.
- **References to addresses are never opened**, not even with a question. Nothing that was asked needs it yet.

Two defects were found by the new tests and corrected: going to the older version ended the comparison, and so did closing it while the older file was in front.

### Questions for the owner {#p4e-017-owner}

1. Is the package accepted without code generation, example files and mock servers?
2. On or off by default? Recommended: on, as the package proposes. Without an OpenAPI file it does nothing.
3. ADR 0122 with the contract 1.0 and the category `api`. Recommended: yes.
4. Generators. Recommended: a later package, beginning with those that a project already has, such as NSwag as a .NET tool or `openapi-typescript` in `package.json`. Sorite would run them only when asked and show the result first.
5. Mock servers. Recommended: with P4E-064, which owns them, and with a decision of its own.

### Limits {#p4e-017-limits}

- Not built: code generation, files of test examples, a tab with the documentation as a page, text on hover for a reference, completion of parts in other files, comparison with a description that a running program gives.
- Endpoints of one project are compared at a time.
- Links and the contents of callbacks are not shown, only the names of callbacks.
- Swagger 2.0 is not read.
- Windows and macOS were not looked at by eye.
- The frozen WebView has no API Explorer.

### CI {#p4e-017-ci}

The push run [53222894292](https://github.com/rowan-smith/Sorite/actions/runs/53222894292) on `a9622440` passed. The extended run [53222996923](https://github.com/rowan-smith/Sorite/actions/runs/53222996923) had three failed jobs, and no test of this package failed in any of them.

- **Windows, file templates:** a defect, [corrected](#p4e-039-ci).
- **Windows, `an_agents_build_is_approved_from_the_agents_window`:** still open, for the third time seen ([before](#p4e-038-ci)). The build was compiling when the 15 s were over and ended 9 s later. The limit stays.
- **macOS, `a_check_still_running_at_the_bound_is_said_to_be_running`: the test looked too early.** It gives an agent's question only 60 ms. On the busy machine the language server had not taken up the text by then, and Sorite said so, correctly: "its current text has not been checked yet". The test expected "still running" at once. With a server that is 300 ms slower it failed on Linux at the same line with the same message. It now asks again after that answer too, with the same time limit, and checks that none of these answers says "No problems".
- **macOS, extension host:** the job was cancelled after 20 minutes and left no log, so the extension host is not verified there by this run.

## P4E-002: Architecture {#p4e-002}

2027-01-02. The Architecture window and diagram of P4-031 are now the bundled extension `sorite.architecture`, on as the owner's specification says. It draws more graphs and can be asked more. The package stays open for [what is left](#p4e-002-left).

### In short {#p4e-002-summary}

- **Three graphs in one window**: the projects of the workspace, the packages of a project, and the callers or types of a symbol. [Guide](../guides/architecture.md).
- **Questions**: what a package uses, what uses it, and all ways between two.
- **Less at once**: filter, problems only, own only, kinds of relations, groups as one box.
- **Compared with a revision**: packages, versions, relations and cycles that came or went.
- **Export** as SVG, JSON and DOT into an unsaved document.
- **Rules can forbid cycles** (`cycles = "error"`). Rules are still checked with the extension off.
- **Lines go around boxes.** Before, a line over several rows went behind what stood between, and looked as if it ended there.

### What each language gives {#p4e-002-languages}

The extension finds nothing by itself. It draws what the [dependency support](../guides/dependencies.md) and the project model know.

| | Projects | Packages and their relations | Modules and imports |
|---|---|---|---|
| Rust | Workspaces and members | From `Cargo.lock` | No |
| .NET | Projects and references | As the Dependencies window has them | No |
| Java and Kotlin, JavaScript and TypeScript, Python, C and C++ | As the project model has them | As the Dependencies window has them | No |

Only Rust was tried with real projects here, with Sorite itself as the largest. The other languages use the same form and were not measured.

### What was asked and what shows it {#p4e-002-evidence}

| Asked | Shown by |
|---|---|
| One graph for all languages | `ide_contracts::graph`, [ADR 0123](../adr/0123-graph-contract.md) |
| Direct, in all and reverse, ways, cycles | `cycles_reach_and_heights_agree_with_their_definitions` checks made-up graphs against a slow and simple way to count; `paths_say_when_there_are_more`; `the_packages_of_a_project_are_followed_and_traced` |
| Places that can be read | `no_line_goes_behind_a_node`, `whoever_uses_is_above_and_lines_seldom_cross`, `places_do_not_overlap_and_what_is_in_sight_is_found` |
| Groups, filters, problems | `a_group_is_shown_as_one_and_keeps_what_is_best_known`, `the_list_has_groups_and_puts_problems_first` |
| Declared, locked, resolved, inferred | The same, and in the summary of each graph |
| Revisions | `packages_are_compared_with_an_older_revision`, `a_comparison_is_said_by_kind_of_change` |
| No cycles allowed | `a_cycle_is_reported_when_the_rules_allow_none` |
| Export, whatever the names are | `what_is_written_is_sound_whatever_the_names_are` |
| No second drawing for the same facts | `the_workspace_and_its_packages_are_drawn_once_for_the_same_facts` |
| Too many | `more_than_fits_begins_with_what_is_near_the_own_projects`, `many_packages_stay_bounded_and_begin_readable` |
| Off leaves nothing, rules go on | `switched_off_nothing_is_drawn_and_nothing_is_kept` |
| Window, keyboard, names for a screen reader | `the_architecture_window_and_diagram_follow_what_is_chosen` |

### Cost {#p4e-002-cost}

Debug build on the Linux virtual machine.

| Made-up graph | Places | What is in sight, each frame |
|---|---|---|
| 100 nodes, 145 relations | 0.2 ms | 0.02 ms |
| 1,000 nodes, 2,793 relations | 3 ms | 0.2 ms |
| 2,000 nodes, 5,741 relations | 6 ms | 0.3 ms |
| 10,000 nodes, 29,268 relations | 31 ms | 1.5 ms |

The two large ones are too wide for one row. Their lines go straight, and can pass behind boxes.

Sorite's own workspace, 109 projects and 175 references, took 11 ms from the question to the picture. Its 673 packages with 2,179 relations took 83 ms, with reading the files. It found one cycle and 37 packages in several versions. A filter took 1 ms, and what uses one package 0.9 ms. Everything but "in sight" is done in the background.

While no view shows a graph there is no work and nothing is kept. No process is started for it. Memory was not measured.

### Sorite's own CLI {#p4e-002-cli}

Session 73. Who else shows architecture and has to follow the switch? 8 calls, 1.4 s, 4 KiB, no language server.

- It showed the AI reference `view:architecture` and the one place that offers the window, and that the WebView has no part in it.
- **It also gave a wrong picture.** By its answer only tests used `architecture_graph`. The copy for a session has the files that Git tracks, and the new module was not among them. Leaving out untracked files is on purpose, so that a local secret stays out, but nothing said so. `dogfood.py` now names them and how to include them.

### Decided on the way {#p4e-002-decided}

- **No new category.** The package proposed "Architecture and Analysis". `code-quality` was there and fits.
- **The same view as before**, so that what was learned and stored for it goes on. The rules, their file and their check did not move.
- **A comparison reads Git and the files that name dependencies.** Nothing is checked out and no package tool runs.
- **Export makes a document.** The person sees all of it, and a message says what is in it, before it is saved anywhere.

### Left {#p4e-002-left}

- Modules and imports: no language support reports them yet.
- Filters for .NET target frameworks and Cargo features.
- A comparison of the projects of a workspace, and not only of packages.
- Change impact, affected tests and public API changes in the diagram. Change impact itself is an experiment and off, and its remaining work is in the package.
- Rules that tell production from tests.
- How often parts change, and change together; coverage, profiling and complexity as colours.
- Implementations of an interface as relations. Types show what they extend.
- PNG. SVG can be converted.
- A column in the language matrices.

### Questions for the owner {#p4e-002-owner}

1. ADR 0123 with the graph form 1.0. Recommended: yes.
2. Is `code-quality` right as its category, instead of a new one? Recommended: yes.
3. Is it accepted with what is left, to be taken up when the sources exist? Recommended: yes. The specification asks to stop for acceptance, and the queue puts that stop at the end of the phase.

### Limits {#p4e-002-limits}

- Windows and macOS were not looked at by eye. No screen reader was used.
- With more than 20,000 places to go around, or more than 40 boxes in a row, lines go straight.

## P4E-061: Dependency Injection {#p4e-061}

2027-01-02. New bundled extension `sorite.injection`, off until switched on.

### In short {#p4e-061-summary}

- **One window for four frameworks**: .NET, Spring, Angular and FastAPI. It lists what is registered by how long it lives, who asks for it, and which class answers. [Guide](../guides/dependency-injection.md).
- **Mistakes before the start**: missing, ambiguous, held too long, in a cycle. Each framework is judged by its own rules. They are in Problems too.
- **From the editor**: **Go to Registration** and **Show Who Asks for This** at the caret.
- **As a diagram** in the Architecture window.
- **What cannot be read is said**, and is not taken for a mistake.

### What was asked and what shows it {#p4e-061-evidence}

| Asked | Shown by |
|---|---|
| The facts of P4-020 and P4-021, no second engine | `ide_language_api::injection` is part of the framework facts; the window uses the framework scan and its report |
| .NET: conditional, keyed and open generic registrations | the tests of `ide-lang-dotnet` for registrations, `a_program_registers_the_classes_of_its_library` |
| Spring: profiles and scopes | the tests of `ide-lang-java`: scope, name, `@Primary`, `@Profile`, `List`, `Optional`, `ObjectProvider` |
| Angular: injectors of components | the tests of `ide-lang-javascript`; which injector answers is not worked out |
| Registrations that only the running program knows | `a_call_that_names_a_type_leaves_only_that_type_open`, and the reader's test with `Scan`, `AddMediatR`, `AddRefitClient` and `RegisterAssemblyTypes` |
| Rules of each framework | the tests of `ide-injection` in `tests/matching.rs` |
| Go to registrations and to who asks | `a_name_at_the_caret_leads_to_its_registration_and_to_who_asks` |
| Old facts are not shown as new | `a_changed_file_is_read_again_and_what_was_read_says_that_it_is_old` |
| The graph, with the renderer of Architecture | `it_is_drawn_as_a_graph` |
| Off leaves nothing, frameworks go on | `nothing_is_left_when_it_is_off` |
| Window, keyboard, names for a screen reader | `the_injection_window_reads_lists_and_leads_to_places` |

### Found on the way {#p4e-061-found}

- **The first picture for the guide showed a false mistake.** `ShopContext` was called missing, though the program had `AddDbContext<ShopContext>`. The sample used `Npgsql.EntityFrameworkCore.PostgreSQL`, and Sorite knew Entity Framework Core only by Microsoft's own packages. It now knows it by the packages of other providers as well, also for the Frameworks window.
- **Calls that Sorite does not know** no longer lead to a false "missing" for the type that they name.
- **Reading C# had become slower**, and was measured before it went out. See the next part.

### Cost {#p4e-061-cost}

A made-up program with 2,000 services in 2,000 files of 60 methods, 8,000 questions. Debug build on the Linux virtual machine, from the question to the answer, three times each.

| | Time |
|---|---|
| Before this package | 4.6 s |
| First version, off | 7.2 s |
| Now, off | 4.7 s |
| Now, on | 4.8 s |

Every framework module parsed a C# file for itself, and there was one module more. All modules now share one tree, and each looks through it once. In an optimised build, reading these files for ASP.NET Core and dependency injection takes 1.5 s, as much as ASP.NET Core alone before. With Entity Framework Core the same takes 1.6 s, by calculation 3.0 s before. Java shares its tree in the same way. It was not measured.

Nothing of this runs until somebody asks. There is no process, no timer and no index for it. Off, the facts are not brought together and the commands are gone. Memory was not measured.

### Sorite's own CLI {#p4e-061-cli}

Session 74. Which languages have several framework modules that parse the same file? 5 calls, 2 of them refused, 0.3 s, 2 KiB, no language server.

- **It helped.** One search named the modules of Java and Python as well, and led to the same correction for Java. In Python, several such frameworks in one project are rare, so it stays.
- **Two refusals were right**: affected tests take no list of files, and framework facts need a scan that a person starts.

### Decided on the way {#p4e-061-decided}

- **Off until switched on**, like the other new extensions. The package proposes on.
- **Spring may hold something shorter** without a warning, because it can put a proxy between them. Sorite cannot see from the source whether it does in every case.
- **A missing bean in Spring is no mistake**, because auto-configuration and libraries register many.
- **Nothing is evaluated.** The package allows evidence from a running container as an option, with an approval of its own. It was not built.

### Questions for the owner {#p4e-061-owner}

1. On or off by default? Recommended: on, as the package proposes. Until somebody asks, it does nothing.
2. The form of these facts, provider contract 3.60. Recommended: yes. Spring Boot (P4E-069) and Angular (P4E-066) build on it.
3. Evidence from the running program. Recommended: not now. It means running the workspace's code.

### Limits {#p4e-061-limits}

- No compiler is asked. Two types of the same name are told apart only by folder and project.
- The parts of a partial class are brought together only within one folder.
- Conditions are shown and not worked out.
- At most 10,000 facts of a project are read, about 2,000 services with four questions each.
- Autofac and other containers, Jakarta CDI, Guice and NestJS are not read.
- Only made-up projects were tried. Windows and macOS were not looked at by eye, and no screen reader was used.
- The frozen WebView has no such window.

## P4E-014: Test Lab {#p4e-014}

2027-01-02. New bundled extension `sorite.test-lab`, off until switched on. The first part of the package is built. [What is left](#p4e-014-left) needs tools or data that Sorite does not have yet.

### In short {#p4e-014-summary}

- **Flaky tests are investigated**, not only marked: run a test again alone or with its file, and see whether the other tests are the cause. [Guide](../guides/test-lab.md).
- **Broke or slower since when**: with the revision before and after, and the results behind it.
- **Cases of parameterised tests** with their values, results and messages, for .NET, Java and Python.
- **No second runner, discovery or history.** What the results say is worked out in `ide-test-lab`, which has no dependencies. The rest is the test explorer, which now keeps more with each result.

### What was asked and what shows it {#p4e-014-evidence}

| Asked | Shown by |
|---|---|
| Each flaky mark shows its evidence; the mark and the window use one rule | `test_lab.rs` of the workbench; the code whose results count is named by the explorer's own mark |
| Run a test again N times, alone or with others, and compare | `repeat.rs` of the test explorer with its test in `test_history.rs`; the picture in the guide is a real pytest run |
| Slower, with a threshold and with the noise | `tests/results.rs` of `ide-test-lab`: a real step, two steps, outliers, and 1,000 series of random times |
| Revision, company and message of each result | `test_history.rs` |
| Cases with values | `test_history.rs`, and with real pytest and JUnit in `tests_real.rs`. The .NET test runs only in CI |
| Nothing runs by itself; names for a screen reader | `test_lab_shows_the_test_at_the_caret_and_runs_nothing_by_itself` |
| Off leaves the test explorer and its results | `off_nothing_of_it_is_there_and_the_results_stay` |

### Found on the way {#p4e-014-found}

- **Random times looked like a slow-down.** With few results, the first rule called tests slower whose times only varied. Now 90 percent of the later results have to be slower than the earlier ones, and the change has to exceed the usual spread. Of 1,000 series without a change, 6 to 12 are still named. A real doubling in the same noise is found in 789 of 1,000.
- **A test was listed as broken** though it failed on code on which it had passed. That is flaky, and it is only there now.
- **Ten runs gave ten notifications.** Now there is one at the end.
- **A large history could have been lost whole.** Sorite does not read a history file over 32 MiB, and the revisions make the file larger. Now a revision is written once for results in a row, and a file that would be too large keeps the newest results of every test. `a_large_history_keeps_its_newest_results` shows it. Before, such a file was written and then not read again.

- **Its window test was wrong**, and failed in the first full check: it waited until the tests were read, and not until the file was open. It now waits for both.
- **A test of its model failed in two of three runs** on a busy machine. It changed the code right after a run, before Sorite had looked at the code for the second time. Such results get no mark of their code, which is right. The test now waits for the mark first, and passed 20 times in a row.
- **One failure is not explained.** In the same check, `suggestions_leave_nothing_behind_in_the_window` found two more controls in the window from the sixth file on. It passed 252 times afterwards, alone, under load and on one processor. The disk was close to full at that time, and Sorite shows a button while it holds back its index for that reason. That would fit, but was not seen. The test now names what is new in the window.

### Cost {#p4e-014-cost}

Linux virtual machine, optimised build, 20,000 tests with 50 results each, three times.

| | Time |
|---|---|
| First version | 0.47 s |
| Now | 0.05 s |

This runs when the window is open and results changed. Closed or off, nothing is worked out, and there is no process, timer or index. The test explorer keeps the additional facts also when Test Lab is off: a revision, a number, and a message for at most the 10 newest failures of a test. Memory was not measured.

### Sorite's own CLI {#p4e-014-cli}

Session 75. Who else reads the recorded results, and who else says "flaky"? 5 calls, 1 refused, 0.5 s, 4 KiB, no language server.

- **It helped.** The second search showed that the explorer has a rule for flaky of its own, and that the window used a second one beside it. Now there is one.
- **The refusal was right**: I passed a field that the text search does not have.
- **No AI tool sees cases or the evidence of Test Lab yet.** The list of tools has affected tests and the results of the last runs. Nothing was added.

### Decided on the way {#p4e-014-decided}

- **Other tests are named as the cause only below 5 percent of chance** (Fisher's exact test). Otherwise the window asks for more runs.
- **Repeated runs are ordinary runs**, one after the other, with the same trust and permission. They stop when one is cancelled or gives no result.
- **At most 50 runs, 200 cases of a test and 10 results of a case.**
- **Provider contract 3.61** adds the name of a case to a test result. Providers that do not set it work as before.

### Left {#p4e-014-left}

- Mutation tools.
- The view of what a test depends on. Since [P4E-049](#p4e-049) pytest notes which tests ran each line; the other languages do not yet.
- Coverage between branches or revisions. P4E-049 compares two results of this session, line by line.
- How exact the suggestion of affected tests is over time. Change impact is an experiment and off.
- Running one case alone, and other orders of tests.
- Two whole runs side by side, and trends of whole suites.
- The environment of a run.
- Cases of GoogleTest and Catch2.

### Questions for the owner {#p4e-014-owner}

1. On or off by default? Recommended: on, as the package proposes. Until somebody opens it, it does nothing.
2. Which mutation tools first? The package proposes cargo-mutants, Stryker.NET and PIT. Recommended: yes, one at a time, and never installed by Sorite itself.
3. Results from a build server as a later package? Recommended: yes.

### Limits {#p4e-014-limits}

- The revision is the one that version control last read before the run. Uncommitted changes are not named.
- A slow-down needs three results before and three after. Times also depend on what else the computer does.
- JUnit under Maven often reports only the number of a case.
- Only made-up projects were tried. Windows and macOS were not looked at by eye, and no screen reader was used.
- The frozen WebView has no such window.

## P4E-049: Coverage Lens {#p4e-049}

2027-01-02. New bundled extension `sorite.coverage-lens`, off until switched on.

### In short {#p4e-049-summary}

- **At each line**: what ran, its branches, and what an earlier run still covered. [Guide](../guides/coverage-lens.md).
- **Which tests ran a line**, from the run itself and never estimated. Today with pytest.
- **No second collector.** The results are those of the test explorer. The extension is a line provider with a manifest.
- **Two defects of coverage itself are corrected**, for everybody: see below.

### What was asked and what shows it {#p4e-049-evidence}

| Asked | Shown by |
|---|---|
| Ran, in part, missed and unknown are distinct; branches only where measured | tests of `coverage_lens.rs` and `coverage_line.rs`; the pictures in the guide are a real pytest run |
| Run, revision and age are shown | `coverage_line.rs` |
| Marks that may be wrong are uncertain or not there | `lines.rs`, with 2 tests of which one makes up edits of a file with many equal lines; `coverage.rs` of the core |
| Choice of the result and of one to compare with | `coverage.rs`; `coverage_lens_says_what_ran_at_the_line_of_the_caret` |
| Tests only from evidence of each test | `line_tests.rs` of `ide-coverage`; `python_coverage_by_test` with real pytest 9.2.0 and coverage.py 7.18.1, also with a project that has contexts of its own |
| Nothing runs by itself; off leaves the results | `the_lens_shows_what_ran_and_by_which_tests_only_while_it_is_on` |
| No data is not zero coverage | The popup says that no coverage is known; results are never merged |

### Found on the way {#p4e-049-found}

- **Marks stayed on old line numbers.** After an edit above them, they stood at the wrong lines, labelled stale. Now they follow their lines, and a changed line has none.
- **Comparing two results compared line numbers.** Code that only moved was listed as newly run or no longer run. Lines are now matched by their text.
- **A count that is none.** coverage.py writes 1 for every line that ran. The popup would have said "once". When no line of a result has a higher count, no count is shown.
- **The names of results were internal ids**, such as `sorite.python/project#.`. They are now the folder and the language.
- **coverage.py's newer way of measuring sees only the first test on each line.** Runs that note tests ask for the older one.

### Cost {#p4e-049-cost}

Linux virtual machine.

| | |
|---|---|
| pytest under coverage.py, 2,000 tests that each call 50 functions, three times | 1.97 s |
| The same, noting the tests | 5.4 s (5.9 s in the first version) |
| After each edit of a file with 20,000 measured lines, build without optimisation | 14 to 20 ms |
| Its notes for the lines on the screen, same build | 0.1 ms |

This project is a hard case, because nearly all of its time is in very small functions. The extra time is coverage.py's own, for writing what each test ran and reading it back. It has a setting of its own, and is asked for only while Coverage Lens is on.

Off, no file is followed, and runs are as they were. There is no process, timer or index. Each result keeps 4 bytes for each line of its files, also when the extension is off. Start-up and memory were not measured apart.

### Sorite's own CLI {#p4e-049-cli}

Session 76. Who reads the marks and the comparison, now that their lines mean something else? 3 calls, none refused, 0.5 s, 2 KiB, no language server.

- **It helped.** Only the editor and the commands of Coverage Lens read the marks, and no crate outside the core depends on line numbers of a comparison staying as they were. Nothing else had to change.
- **No AI tool reads coverage**, so none can name the tests of a line yet. Nothing was added.

### Decided on the way {#p4e-049-decided}

- **A new result is shown when it arrives**, also when an older one was chosen, and the comparison ends with it. Otherwise the editor would show old marks after a run.
- **Lines that are next to each other are one place** for the two commands that go to missed lines.
- **Agents' runs do not note tests.** They would take longer, and no tool reads it.
- **The notes of a run are not trusted.** At most one million pairs and 100,000 tests are read. A file that does not fit is left out, and the coverage counts.
- **Provider contract 3.62** has a coverage run name such a file. Providers that do not stay as they were.

### Left {#p4e-049-left}

- Which tests ran a line, for the other languages. Coverlet, JaCoCo and cargo-llvm-cov would need one run for each test, or an agent of their own. Jest and Vitest need a look.
- Results that outlast a restart, and with them a comparison between branches.
- Results of several targets side by side. Each run is a result of its own, and none are merged.

### Questions for the owner {#p4e-049-owner}

1. On or off by default? The package proposes on. Recommended: on. Without a coverage result it does nothing.

### Limits {#p4e-049-limits}

- Two lines with the same 32-bit hash count as the same line.
- Very large differences between two versions of a file are not followed; the changed part then has no marks.
- Only made-up projects were tried. Windows and macOS were not looked at by eye, and no screen reader was used.
- The frozen WebView shows none of it.

## P4E-012: Binary Explorer {#p4e-012}

2027-01-02. New bundled extension `sorite.binary-explorer`, off until switched on. The first part of the package is built: why a program is large, and what grew. [What is left](#p4e-012-left).

### In short {#p4e-012-summary}

- **What makes it large**: by crate or namespace, by function and by section, for ELF, PE, COFF and Mach-O. [Guide](../guides/binary-explorer.md).
- **What grew**: after a new build, or compared with any other file.
- **Every figure says where it comes from**: the symbol table, an estimate, or exported names only.
- **No second inspector.** Symbols, disassembly and source lines stay in the artifact inspector. A function leads there.
- **Nothing is run.** No tool, no build, no network, no new dependency and no unsafe code.

### What was asked and what shows it {#p4e-012-evidence}

| Asked | Shown by |
|---|---|
| Sections, needed libraries, build id, protections | `size.rs` of `ide-artifacts-native` and its `facts.rs` |
| Sizes agree with a reference tool | `an_added_dependency_is_what_grew`: each function of the added crate has the size that `nm -S` says, each section the one of `size -A`. By hand: cargo-bloat 0.12.1 gives the same sizes for the largest functions, and 7.7 KiB for the crate where Sorite says 7,929 bytes |
| A build with an added dependency names it as what grew most | the same test, on a real `cargo build --release` |
| Each figure names its method | `method` of the window's model; `every_format_is_read_and_says_how_its_sizes_were_found` |
| Damaged files | `what_is_no_program_is_refused_and_damage_never_ends_sorite`: four files cut off at every seventh byte, and with each byte in turn changed |
| Disassembly of a function | `binary_explorer_shows_what_makes_a_program_large_and_what_grew`, in the window |
| Off leaves nothing | `what_is_cancelled_closed_or_off_leaves_nothing` |
| Files outside the folders, and links that lead there, are refused | `what_cannot_be_read_says_why_and_keeps_what_was_shown` |

cargo-bloat counts `core`, `alloc` and the libraries inside `std` as `std`. Sorite lists them one by one.

### Found on the way {#p4e-012-found}

- **Parsers of highlighting are the largest single thing in Sorite itself.** In the development build, the tables of 14 tree-sitter grammars take 16 MB. They are C, so they are under **(no crate or namespace)**.
- **Names that compilers make up change with every build.** The same build has 28,093 constants of 4.8 MB named only by a number. Compared by name, all of them would be both new and gone. They are counted as one.

### Cost {#p4e-012-cost}

Linux virtual machine, optimised build.

| | Time | Most memory |
|---|---|---|
| `librustc_driver`, 158 MB, 108,000 names | 0.27 s | 65 MB |
| Sorite's development build, 649 MB, 478,000 names | 1.3 s | 284 MB |

It keeps the names while a file is shown, 162 MB for the second. Closing the file lets go of them. A usual release build of a small program takes 3 ms.

Off, there is a manifest and nothing else: no thread, timer or file is looked at. On, nothing is read before somebody asks. While the window is shown with a file, its size and time are looked at every 2 seconds. Start-up and memory of an inactive Sorite were not measured apart.

### Sorite's own CLI {#p4e-012-cli}

Session 77, about the correction below: who else would act on an old manifest? 5 calls, none refused, 0.7 s, 4 KiB, no language server.

- **It helped.** An agent that waits for the project model always has it read again, so agents were not affected. The same search showed that one function decides which files are manifests.
- **Nothing failed.** Two files over 256 KiB are left out of searches, and it says so.

### An edit of a package that nobody noticed {#p4e-012-manifests}

The full check before this package failed once in a test of P4E-002, which asked for the projects again while the first search ran. That asks for nothing. The test was wrong, and it showed two defects:

- **Packages of a workspace were not watched** unless their folder was open in the Project window. After `cargo add` in a terminal, Sorite kept the old references. Folders with a manifest are now watched, at most 1,024, within the limits that watching already has.
- **An edit during the search for projects was lost**, because their folders are watched only after it. Manifests written since the search began are now read again. On Linux, an edit in the same tick of the clock as its start, up to 10 ms, can still be missed.

`a_manifest_edit_before_the_first_event_is_not_lost` and its counterpart for polled folders fail without the second correction; `a_cycle_is_reported_when_the_rules_allow_none` fails without the first.

### Decided on the way {#p4e-012-decided}

- **Category `build-tools`**, which exists. The package proposed a tools category.
- **The base scope of the package was taken as it is written**, since the owner's message seems to continue an earlier one.
- **Off at first**, like each new window.
- **The file must be in an open folder**, as for the artifact inspector.
- **A new build is offered, not read by itself.** A linker may still be writing it, and a large one takes a second.

### Left {#p4e-012-left}

- Sizes by source file and compile unit, from debug information, and linker maps.
- WebAssembly, `.pdb` files, static libraries and Mach-O files for several processors. Reading WebAssembly needs another feature of the `object` library.
- A treemap, and what the profiler measured beside each function.
- Links from a call to the function that it calls.
- Generic code by who asked for it.
- The view of bytes belongs to the hex editor (P4E-058).

### Questions for the owner {#p4e-012-owner}

1. Is the scope right? The message seemed to continue an earlier description.
2. On or off by default? The package proposes on. Recommended: on. It reads nothing until asked.
3. Should tools such as Bloaty be offered in the catalogue? Recommended: no, until something needs them.

### Limits {#p4e-012-limits}

- No real Windows program and no linked macOS program was read, only object files of both. Windows and macOS were not looked at by eye, and no screen reader was used.
- C++ was tried with a small program only.
- The frozen WebView shows none of it.

### CI, also for P4E-002, 061, 014 and 049 {#p4e-012-ci}

| Run | On | Result |
|---|---|---|
| [53228827557](https://github.com/rowan-smith/Sorite/actions/runs/53228827557), push | `c87b9575`, P4E-002 | passed |
| [53234695013](https://github.com/rowan-smith/Sorite/actions/runs/53234695013), push | `ca83601d`, P4E-061 | **not verified**: Linux reached the 45 minutes of the job, the macOS job was cancelled |
| [53234740764](https://github.com/rowan-smith/Sorite/actions/runs/53234740764), extended | `ca83601d`, P4E-002 and 061 | two jobs failed: Linux filled its disk while linking, and on Windows the agent's build in a window |
| [53250678014](https://github.com/rowan-smith/Sorite/actions/runs/53250678014), push | `22b4bbab`, P4E-014 and 049 | **not verified** on Linux: 45 minutes again |
| [53250731306](https://github.com/rowan-smith/Sorite/actions/runs/53250731306), extended | `22b4bbab`, P4E-014 and 049 | one job failed, Windows, with the two tests below; 30 passed |
| [53254713886](https://github.com/rowan-smith/Sorite/actions/runs/53254713886), push | `56a0cf0e`, P4E-012 | passed |

Causes, each corrected without a longer limit:

- **The Linux job ran out of time while it still compiled.** A cancelled job saves no cache, so the next push was no faster. A push that tests both the core and the window now does so in two jobs ([CI time](../testing/ci-strategy.md#ci-time)).
- **`an_agents_build_is_approved_from_the_agents_window`, Windows.** It waits for a real build, and was made to run by itself. That was done for Linux only; on Windows it still ran beside 360 others. Windows and macOS now use the same list, and a test holds the workflow to it. Whether 15 s are then enough on Windows is open until that has run.
- **`the_carets_line_says_who_changed_it_and_edits_do_not_ask_again`, Windows: the harness raced.** It counts how often a provider is asked. Windows told of the files that the test had written itself only after the count began, and a change on disk is a good reason to ask again. Nothing changes on disk in this test, so nothing is watched in it any more. What it asserts is the same.

## P4E-058: Hex Editor {#p4e-058}

2027-01-02. New bundled extension `sorite.hex-editor`, off until switched on. The part that reads is built. Changing bytes waits for the owner's review of [ADR 0124](../adr/0124-byte-documents.md), as the package asks. Nothing of that is built.

### In short {#p4e-058-summary}

- **A file of any size as bytes**, in a tab: offsets, hexadecimal digits and text. [Guide](../guides/hex-editor.md).
- **Finding** bytes with open digits, and text as UTF-8 or UTF-16; **going** to an offset; **numbers** at the cursor in both byte orders.
- **Comparing** two files, with what was put in or taken out.
- **Binary Explorer leads there**: **Show Bytes** in the menu of a function, a piece of data or a section.
- **It writes nothing and runs nothing.** No process, no network, no new dependency and no unsafe code.

### What was asked and what shows it {#p4e-058-evidence}

| Asked | Shown by |
|---|---|
| Huge files without loading them | `a_file_larger_than_four_gigabytes_takes_little_memory`: a file of 5 GB, never more than 64 pages of 64 KiB in memory |
| Offsets beyond 32 bits | the same test, `places_beyond_four_gigabytes_are_right` (6 GB) and `places_in_a_huge_file_are_exact` (5 TB, the rows of the window) |
| Search of patterns | `finding_agrees_with_looking_at_every_place`: 300 random files and patterns, forwards and backwards, against the plain way; `bytes_are_found_wherever_the_parts_end` |
| Numbers in both byte orders | `bytes_are_read_as_numbers_in_both_orders` |
| Comparison that says when it is not exact | `what_is_outside_of_the_differences_is_equal`: 400 random pairs, the new file is made again from the old one and the differences; `many_differences_end_in_one_that_says_so` |
| NUL and bytes that are no text | `nul_bytes_and_bad_text_are_shown_as_they_are` |
| Changes by other programs | `a_file_that_changed_is_never_mixed_with_what_it_was` |
| Links, folders, missing files | `what_may_not_be_read_is_refused`, `a_link_out_of_the_folder_is_not_followed` |
| Selecting, copying, keyboard, both files of a comparison | `a_file_is_looked_through_as_bytes`, in the window |
| Off leaves nothing | `nothing_is_left_when_the_extension_is_off` |
| The same bytes as `objdump` from Binary Explorer | `functions_sections_and_namespaces_have_the_sizes_that_nm_says` and `every_format_is_read_and_says_how_its_sizes_were_found`, for ELF, Mach-O and COFF |

Inserting, deleting, undo, read-only files and failed saves belong to the part that writes.

### Cost {#p4e-058-cost}

Linux virtual machine, optimised build, file in the system's cache, with other builds running at the same time.

| | Time |
|---|---|
| Find 7 bytes in 1 GB of random bytes, to the end | 0.46 s |
| The same backwards | 1.0 s |
| Find with an open digit in the first byte | 1.3 s |
| Compare two equal files of 1 GB | 0.19 s |
| Match two files of 16 MiB with nothing in common | 0.49 s |
| Match two files of 16 MiB with 1,000 bytes put in | 0.14 s |

One file keeps at most 4 MiB. While two files of different sizes are matched, the part that differs is in memory, at most 16 MiB of each, and an index of it that was estimated at 40 MB and not measured.

Off, there is a manifest and nothing else. On, nothing is read before a file is opened. While a tab with bytes is shown, the file's size and time are looked at every 2 seconds. Start-up and memory of an inactive Sorite were not measured apart.

### Found on the way {#p4e-058-found}

- **The first matching was wrong to take any equal part.** In a file that repeats itself, a changed byte made 3,264 bytes different, because an equal part further on was found first. The place as far on as in the old file is now tried first, and then the nearest one.

### Sorite's own CLI {#p4e-058-cli}

Session 78, about a new kind of tab: what else acts on tabs, and would it act rightly on this one? 7 calls, none refused, 0.6 s, 14 KiB, no language server.

- **It helped.** Closing the others, pinning and splitting work for any tab. **Copy Path** did not: it would have said that the tab has no file. Corrected, and in the window test.
- **Nothing failed.** Two files over 256 KiB are left out of searches, and it says so. One of them is the window's main file, which had to be looked at in another way.

### Decided on the way {#p4e-058-decided}

- **Any file that the person picks can be opened**, also outside of the open folders, as a text file can. Files inside a folder follow that folder's permissions.
- **No open file is kept.** Each page is read through a file that is opened anew and compared with what it was. A build on Windows can therefore replace a program that is shown.
- **Files of one size are compared at the same offsets.** For data with fixed places that is what is meant.
- **Off at first**, like each new window.

### Left {#p4e-058-left}

- Everything that writes: [ADR 0124](../adr/0124-byte-documents.md).
- Opening certain kinds of files as bytes by themselves. Today a file whose bytes are no text is refused with the offset of the first such byte, and that message does not lead here yet.
- Tabs with bytes coming back after a restart.
- Names and colours for the parts of known formats. The artifact inspector knows some of them.
- Files in remote folders.

### Questions for the owner {#p4e-058-owner}

1. May the part that writes be built as ADR 0124 proposes?
2. On or off by default? The package proposes on. Recommended: on. It reads nothing until a file is opened.

### Limits {#p4e-058-limits}

- Windows and macOS were not looked at by eye, and no screen reader was used. Each row has its bytes as words for one.
- The test with 5 GB does not run on Windows, where the file would take that much of the disk.
- The frozen WebView shows none of it.

## P4E-059: JSON Schema Studio {#p4e-059}

2027-01-02. New bundled extension `sorite.json-schema`, off until switched on. The checker itself is part of Sorite and was corrected for everyone.

### In short {#p4e-059-summary}

- **The schema engine tells the drafts apart**: 4, 6, 7, 2019-09 and 2020-12. Before, every schema was read with the keywords of all of them. This needs no extension.
- **Schemas in several files.** A schema in a file brings the files that it refers to. Before, such a reference was not followed. This needs no extension either.
- **Writing a schema**: checked by its draft's own schema, with remarks, help, completion, Go to Definition and Find Usages across files.
- **The window**: the schema as a tree, checking a file, example data, comparing versions, and which files a schema is for. [Guide](../guides/json-schema.md).
- **No second engine.** Checks are those of the shared engine, example data is made by Data Tools, files are read the way the API Explorer reads them. No new dependency, no process, no network, no unsafe code.

### Drafts that are supported {#p4e-059-drafts}

The required cases of the [JSON Schema Test Suite](https://github.com/json-schema-org/JSON-Schema-Test-Suite), downloaded by hand, with the schemas it refers to. The test `json_schema_cases` fails when a case outside of the two groups below is judged wrong.

| Draft | Judged right | Of |
|---|---|---|
| Draft 4 | 804 | 969 |
| Draft 6 | 1,081 | 1,305 |
| Draft 7 | 1,277 | 1,677 |
| 2019-09 | 1,641 | 2,083 |
| 2020-12 | 1,671 | 2,125 |

**Every miss is about `format` or `$vocabulary`**, which are not followed, and the window says which formats it did not look at. Recursive and dynamic references have no gap in these cases. The suite's optional cases were not run. The OpenAPI 3.1 and 3.2 documents of the OpenAPI Initiative are judged as before.

### What was asked and what shows it {#p4e-059-evidence}

| Asked | Shown by |
|---|---|
| Official cases for each draft, recursive and dynamic references | the table above |
| Wrong draft, invalid schema | `a_schema_is_checked_as_one_and_what_does_nothing_is_said` |
| References across files, definitions and uses | `references_are_followed_and_found_across_files` |
| Help and completion of the draft | `keywords_are_explained_and_names_offered` |
| Checking a file, with the place of the value and of the rule | `a_schema_is_shown_and_a_file_checked_with_it`, in YAML and TOML, with text that is not saved |
| Example data is the same again, is checked, and a failure is shown | `samples_are_the_same_again_and_say_what_they_do_not_follow` |
| Comparing with a file and a revision | `versions_are_compared_with_a_file_and_with_what_was_committed`, and seven tests of the comparison in `ide-json-schema` |
| Binding files, and a file that changed on disk | `files_are_bound_to_a_schema_in_the_projects_own_file` |
| Nothing from the web, nothing outside the folder, endless references end | `a_hostile_schema_opens_no_connection_and_no_file_outside_and_ends`, with a listening port that must stay silent |
| The window, and off leaves nothing | `json_schema_studio_shows_checks_and_compares` |

### Cost {#p4e-059-cost}

Linux virtual machine, optimised build. The Stripe description of 8.1 MB is checked with the OpenAPI schema in 112 ms.

| | `tsconfig.json`'s schema, 406 KiB | 15,000 definitions that refer to each other, 2.2 MiB |
|---|---|---|
| Opened and known as a schema | 25 ms | 528 ms |
| Read for the window | 12 ms | 375 ms |
| A small file checked | 4 ms | 134 ms |
| Ten values made and checked | 8 ms | 171 ms |

A schema with more than 250,000 values is refused, and the window says so.

All of it runs on the background lanes. Off, there is a manifest and nothing else. On, an open JSON or YAML file is looked at for a `$schema` after it was parsed, and nothing more until it is a schema. Start-up and memory of an inactive Sorite were not measured apart.

### Found on the way {#p4e-059-found}

- **The engine was wrong in ways that the official cases show**: words beside a `$ref` counted in Draft 7, `1.0` was no whole number, equal lists were not seen as equal in `uniqueItems`, an `$id` inside a schema was not followed, and `multipleOf` was off for some fractions. Corrected.
- **A deep schema could end the program.** An API answer was checked on a small stack. Checks now run with the room that their limits need.
- **Some schemas that come with Sorite have words beside `$ref`** in Draft 7, which do nothing by the specification and are now ignored: those for GitHub workflows, `tsconfig.json`, `appsettings.json`, `launchSettings.json` and clangd. They are the unchanged files of their authors.

### Sorite's own CLI {#p4e-059-cli}

Session 79, about what else asks the schema engine, and where the editor asks the core instead of a language server. 13 calls, none refused, 1.6 s, 21 KiB, no language server.

- **It helped.** All places that ask the engine were in one answer, and none was forgotten when its limits changed. Of the places that serve structured files, renaming is the only one where a description of an API has an answer and a schema does not; that is now under what is left.
- **Limits.** Two files over 256 KiB are left out of searches, as before.

### Decided on the way {#p4e-059-decided}

- **A schema that names no draft is read with every keyword**, as all were before.
- **Example data follows references into other files**, by putting the files together before it is made. Data Tools itself still knows one file. The members of such data come in alphabetical order.
- **A comparison never says that two versions fit.** It says what each keyword does, and "unclear" where that does not follow from it.
- **The line that binds files is written into the project's file and not saved**: the person sees it and can undo it.
- **Off at first**, like each new window.

### Left {#p4e-059-left}

- Renaming a definition with its references, as API descriptions have it.
- Checking `format`; following a `$vocabulary`; patterns that only JavaScript has.
- Example data that follows patterns, `not`, `if` and the like.
- Downloading a schema on the web from a reference in the window. The question in the status bar is the only way.
- The comparison of API descriptions has its own comparison of schemas. Bringing both together waits for the acceptance of P4E-017.

### Questions for the owner {#p4e-059-owner}

1. On or off by default? The package proposes on. Recommended: on. It does nothing until a schema is open.
2. Are the five drafts above, and `format` as a note, right for the first version?

### Limits {#p4e-059-limits}

- Windows and macOS were not looked at by eye, and no screen reader was used.
- The frozen WebView shows none of the window. Checks and remarks appear there as problems.

## P4E-065: Snapshot Testing {#p4e-065}

2027-01-02. New bundled extension `sorite.snapshot-testing`, off until switched on.

### In short {#p4e-065-summary}

- **New values of six tools are listed with what differs**: insta, Verify, Jest, Vitest, jest-image-snapshot and syrupy, as text or as pictures. [Guide](../guides/snapshots.md).
- **Accepting is one change.** A dialog names each file first. All files change or none, and Undo brings all of them back, also deleted ones.
- **A new value is never guessed.** It is offered when the tool wrote it to a file, or when what the run printed fits the kept value line by line and was not cut. Otherwise the window says that it is not known.
- **No second runner, comparison or store.** Tests, results and revisions are those of the Tests window; text and pictures are compared by the engines that were there. No new dependency, no process, no network, no unsafe code.

### What was asked and what shows it {#p4e-065-evidence}

| Asked | Shown by |
|---|---|
| Snapshot files and their tests, for each tool | ten tests in `ide-snapshots`, over files that insta, Jest 30.5.2, Vitest 5.1.2 and syrupy 8.0.2 wrote; Verify's names were checked with Verify.Xunit on .NET 10 |
| Candidates that no test uses, with uncertainty | `snapshots_are_found_with_their_tests_and_what_differs` |
| Expected and new, as lines and side by side | `a_comparison_keeps_to_what_changed`, and the window test |
| Same data, written differently | `ide-snapshots` and the window's words |
| Tolerance and ignored areas only when chosen, with the figures without them | `pictures_are_compared_exactly_unless_a_person_allows_more` |
| One and many, exact paths, one undo | `accepted_values_are_written_together_and_taken_back_together` |
| A failure in any step changes nothing | `a_step_that_fails_leaves_every_file_as_it_was`, for each of seven steps |
| An expected value that changed, or is open and not saved | `what_changed_since_it_was_read_is_never_overwritten` |
| Rejecting, and taking that back | `a_new_value_that_is_turned_down_is_deleted_and_can_come_back` |
| Links out of the folder | `a_link_leads_nowhere_else` |
| No hostile file name in a command to copy | `a_command_never_holds_what_a_shell_reads_in_another_way` |
| Nothing accepted by itself; off leaves nothing | `a_snapshot_is_accepted_only_after_its_files_are_named` |

Jest, Vitest, insta and syrupy themselves do not run in these tests: what they wrote and printed was recorded once and is kept as files.

### Cost {#p4e-065-cost}

Linux virtual machine, **unoptimised** build, 1,600 snapshot files with 11,000 values, 100 of them waiting.

| | |
|---|---|
| First look | 97 ms, on a background lane |
| Read again | 77 ms, on a background lane |
| Asking whether a file changed, at most every 2 s while the window shows | 0.1 ms |
| Accepting 100 values, 200 steps on the disk | 0.9 s |

Off, there is a manifest and nothing else. On, nothing is read until the window shows, and what was read is forgotten when it closes. Start-up and memory of an inactive Sorite were not measured apart.

### Changed for everyone {#p4e-065-shared}

- **Undo of a proposal brings deleted files back**, up to 16 MiB each and 64 MiB together, while Sorite runs. Before, a deletion stayed. Two tests that recorded the old behaviour now expect everything back. After a crash, and for deletions from the Explorer, nothing changed.
- **A file operation can write a whole text** (`ResourceOp::Write`), with the text before it kept for undo and for a rollback after a crash.
- **What Vitest prints about a snapshot is kept with its test.** Before, the failed test only said that it did not match.

### Found on the way {#p4e-065-found}

- **Enter on a group in several lists opened and closed it at once**, for example in Problems and Test Lab: it counted as a key and as a click. Corrected in the shared row.
- **A new value that is a link** to another file was offered first. It is not any more; the test found it.

### Sorite's own CLI {#p4e-065-cli}

Session 80, about who else relies on a deletion that cannot be undone, and which lists take Enter twice. 10 calls, none refused, 0.9 s, 27 KiB, no language server.

- **It helped.** It showed that the fault was in more windows than the four that I had corrected by hand, so the correction went into the shared row.
- **Limits.** Two files over 256 KiB are left out of searches, as before.

### Decided on the way {#p4e-065-decided}

- **Values in the source, and syrupy's, are accepted by the tool.** The window gives the command and does not run it.
- **Tolerance and areas are for looking only.** They are not kept, and nothing is accepted because of them.
- **Files that may not be used any more are never deleted here.**
- **Off at first**, like each new window.

### Left {#p4e-065-left}

- Playwright's pictures, binary snapshots of insta, new values of syrupy.
- Running a tool's own update, which needs its own approval each time.
- Deleting snapshots that no test uses.
- Drawing an area to leave out with the pointer.

### Questions for the owner {#p4e-065-owner}

1. On or off by default? The package proposes on. Recommended: on. It reads nothing until its window is open.
2. Are these six tools right for the first version?
3. Is no tolerance by default right for pictures? Recommended: yes.
4. Should Sorite run a tool's update command after a question, or is copying it enough? Recommended: copying for now.

### Limits {#p4e-065-limits}

- Windows and macOS were not looked at by eye, and no screen reader was used.
- The frozen WebView shows none of the window.
- A crash in the middle of accepting: the next start offers to put written files back, but not deleted ones.

### CI, also for P4E-012, 058 and 059 {#p4e-065-ci}

| Run | On | Result |
|---|---|---|
| [53254879928](https://github.com/rowan-smith/Sorite/actions/runs/53254879928), extended | `56a0cf0e`, P4E-012 | one job failed, Windows: three tests that spelt paths as Linux does, corrected in `9bc7d901` and `a1545e14` |
| [53258494586](https://github.com/rowan-smith/Sorite/actions/runs/53258494586), push | `8cabde81`, P4E-058 | failed on Windows: an import that only Unix tests use, corrected in `0e79eb6c` |
| [53258741598](https://github.com/rowan-smith/Sorite/actions/runs/53258741598), extended | `8cabde81`, P4E-058 | the same import; the Windows tests **did not run** |
| [53266497725](https://github.com/rowan-smith/Sorite/actions/runs/53266497725), push | `2fd46874`, P4E-059 | the same import, and the WebView memory below |
| [53266904607](https://github.com/rowan-smith/Sorite/actions/runs/53266904607), extended | `0e79eb6c`, P4E-059 | the Java test below failed. Two jobs, Linux and Windows, **were stopped at their time limit**, so what they had not reached is not verified. No test had failed until then. [What was done](#p4e-054-ci) |
| [53266905471](https://github.com/rowan-smith/Sorite/actions/runs/53266905471), push | `0e79eb6c`, P4E-059 | passed |
| [53270929576](https://github.com/rowan-smith/Sorite/actions/runs/53270929576), push | `aede1cbd`, P4E-065 | passed |

**Lint for Windows now runs here before each push**, as the one for macOS does.

Two failures are **open**. Neither is in code that these packages changed, and no limit was changed:

- **The frozen WebView on Linux kept 107 MiB after a collection** (limit 80), and 95 MiB before it. All 20 editor views were gone. This differs from [the earlier case](./phase-4h-validation.md#p4h-019-webview), where a collection brought it down to 4 MiB, so that explanation does not cover it. One run; not reproduced.
- **`java_tests_through_maven_surefire`, one of its steps**: running only the nested class `CartTest$Empty` ended after 7 s without a result. The same Maven 3.10.2 passed it before, and three runs at the same time here passed, with Maven 3.9.11. The test did not keep what Maven printed, so the cause is not known. It now does.

## P4E-054: Build Detective {#p4e-054}

2027-01-02. New bundled extension `sorite.build-detective`, off until switched on.

### In short {#p4e-054-summary}

- **It reads what Cargo and MSBuild write about a build**, and says what took long, what set the end, why something was built again, and what failed. [Guide](../guides/build-reports.md).
- **A build with a report is the ordinary build task** with one or two more arguments, the same permission and the same output. Nothing is cleaned, restored or repeated for it.
- **Reasons are the tool's own words.** Where a report holds none, the window says that and gives no guess.
- **The times were compared with MSBuild's own.** The compiler's 2,372 ms in the test log is the number of MSBuild's performance summary.
- No new dependency (`flate2` and `serde_json` were there), process, network use, store or unsafe code.

### What was asked and what shows it {#p4e-054-evidence}

Recorded with .NET SDK 10.0.405 (MSBuild 18.9.25) and Cargo 1.97.0.

| Asked | Shown by |
|---|---|
| MSBuild's log: projects, targets, tasks, times | `an_msbuild_log_says_what_took_long` |
| Cargo's timings, parallelism, what set the end | `cargos_page_says_what_set_the_end` |
| Waiting and work kept apart | `time_that_is_covered_twice_counts_once`, `what_ends_when_another_starts_did_not_run_with_it` |
| Rebuild reasons only from evidence | `an_msbuild_log_says_why_it_was_built_again`, `cargo_says_why_in_its_output` |
| Comparing, with what makes builds unlike | `two_builds_are_compared_and_what_makes_them_unlike_is_said` |
| Damaged, older and unknown reports | `a_damaged_log_is_an_answer_and_not_a_crash`, `a_log_of_an_older_msbuild_is_refused_with_its_version`, `a_page_in_another_form_says_what_is_missing` |
| A real build with Cargo, one again, one that fails | `a_build_of_cargo_says_what_it_did_and_why` |
| A real build with the .NET SDK | `a_build_with_a_report_says_why_it_was_built_again`, for CI also with SDK 11 |
| No build without trust | `a_folder_without_trust_builds_nothing` |
| A file outside the folder is refused | `a_report_file_is_read_when_it_is_opened` |
| Bounded, and off leaves nothing | `only_a_few_reports_are_kept`, `nothing_is_left_when_it_goes_off`, and the window test |

### Cost {#p4e-054-cost}

Linux virtual machine, **unoptimised** build, a solution of 60 projects: logs of 4.9 and 4.6 MB with 24,794 and 24,435 steps.

| | |
|---|---|
| Reading one log, on a background lane | 366 and 355 ms |
| Memory of the process for both reports | 17 MiB more |
| The rows of a level | 2 to 4 ms, and only after something was chosen |
| Comparing both | 8 ms |

Off, there is a manifest and nothing else. On, nothing is read, watched or timed until a person opens a report or builds with one. What writing a report costs the build itself was not measured.

### Found on the way {#p4e-054-found}

- **The time of a project counted its waiting for other projects.** It does not any more.
- **Rows stayed in memory when the extension went off** while its window was open. The window test found it.
- **A comparison that could not be made showed nothing at all.** Now the report is shown by itself, with the reason.

### Sorite's own CLI {#p4e-054-cli}

Session 81, about how Sorite starts builds and where a report can come from. 10 calls, none refused, 2.3 s, 11 KiB, no language server. It ended at its limit of 15 minutes.

- **It helped.** The outline of the Binary Explorer gave the pattern for opening a file, and a search found `run_task_config` with its `extra_args`, so no second way to start a build was written.
- **It did not help** where I guessed a name that did not exist: several searches found nothing.
- **Limits.** Two files over 256 KiB are left out of searches, as before.

### Decided on the way {#p4e-054-decided}

- **Only Cargo's reports say what set the end.** MSBuild does not record which step waited for which, and the window says so.
- **MSBuild's log goes to a private folder** and is deleted after reading, because it can hold environment variables. Its copy of the project files is left out (`ProjectImports=None`).
- **Its own small reader for the binary log.** Microsoft's is a .NET library and would need another process.
- **Reports are not kept after Sorite quits.** That avoids a second history of builds.

### Left {#p4e-054-left}

- Gradle, CMake and Ninja.
- Logs of MSBuild before format 18, and reasons in other languages than English.
- Reasons for a Cargo page that was opened from a file: the page does not hold them.
- A picture of the steps over time, exporting, and reports from CI.

### Questions for the owner {#p4e-054-owner}

1. On or off by default? The package proposes on. Recommended: on. It does nothing until a report is asked for.
2. Are Cargo and MSBuild the right first two? Recommended next: Gradle.
3. Should reports stay after Sorite quits? Recommended: no.

### Limits {#p4e-054-limits}

- Windows and macOS were not looked at by eye, and no screen reader was used.
- The frozen WebView shows none of the window.
- Cargo promises no fixed form for its page. Another form is refused with what is missing.

### CI {#p4e-054-ci}

- **The full local check stopped once**, at a test of P4H-019 that asks for the project summary. The test writes a `Cargo.toml` after it opened the folder, so the change of that file can start one more search for projects. Asked in that moment, the answer is that projects are not known yet, which is right. The test now waits for the projects, as an agent can. It still checks that no language server starts.
- **Two jobs of the extended tier ran into their time limit** in run 53266904607: Linux after 45 minutes and Windows after 60. On Windows 34 of them were the build. A job that is stopped stores no cache, so the next one starts from nothing again. Linux and Windows now test the core and the window in two jobs each, as branch pushes on Linux did already. No limit is longer and each test still runs once (`test_the_two_halves_of_windows_are_the_whole_workspace`, `test_core_and_window_are_tested_in_two_jobs`).

## P4E-057: Generated Code Explorer {#p4e-057}

2027-01-02. New bundled extension `sorite.generated-code`, off until switched on.

### In short {#p4e-057-summary}

- **It shows code that no person wrote**: the files of build scripts, source generators and annotation processors, macros expanded, and C and C++ after the preprocessor. [Guide](../guides/generated-code.md).
- **Nothing is run to find files**, and they are looked for only when a person asks.
- **A file says what it was made from, and whether that changed since**, by checksum where one is recorded and by time otherwise. Where nothing is recorded, the state is "Not known", with the reason.
- **A line leads to its source and back** where the generator wrote that down, and nowhere else. No line is guessed.
- No new dependency, process kind, network use, store or unsafe code. Macros are expanded by the language server that is there, and builds and the preprocessor run as tasks and listings do already.

### What was asked and what shows it {#p4e-057-evidence}

The files that the tests read were written by the tools themselves: .NET SDK 10.0.405, Cargo 1.97.0, MapStruct 1.6.3, Bison, Clang and GCC.

| Asked | Shown by |
|---|---|
| Rust macro expansions, nested ones too | `macro_expansion_is_offered_only_by_a_server_that_expands_macros` and the picture in the guide, by rust-analyzer |
| C and C++ preprocessor | `macros_of_c_are_expanded_and_each_line_leads_back`, `headers_of_the_system_are_one_line_each` |
| .NET source generators | `what_source_generators_make_is_kept_when_asked`, a real build, for CI also with SDK 11 |
| Java annotation processors | `attributes_name_the_generator_and_its_version` |
| Generator, version, inputs | `files_are_found_with_who_wrote_them_and_from_what`, `first_lines_name_the_generator_and_the_source` |
| Stale output, several generators | the same test: one source changed by time, one by content |
| To the origin and back; no origin where there is none | `a_line_leads_to_where_it_came_from_and_back`, `bisons_own_code_has_no_origin_and_that_of_a_person_has` |
| Hostile text | `strange_lines_are_no_origins_and_no_crash` |
| Build scripts: variables that they name are not shown | `a_build_script_says_what_it_read_and_no_variable_is_shown` |
| No compiler without trust | `the_preprocessor_runs_only_with_permission` |
| Not edited in place; off leaves nothing | `a_listed_file_is_not_edited_and_nothing_is_left_when_it_goes_off`, and the window test |
| Agents get no text of files outside their folders | `listings_are_made_only_of_the_projects_sources` |

### Cost {#p4e-057-cost}

Linux virtual machine, **unoptimised** build, on a background lane.

| | |
|---|---|
| Sorite's own build folder, 609 MB of build script output, 48 files found | 54 ms, and 13 ms when asked again |
| 4,000 Razor pages, each with its checksum | 1.6 s |
| Asking, on the window's thread | 0.07 to 0.3 ms |
| Memory of the process for the 4,000 | 88 MiB more, **with Sorite's own indexing of those 8,000 files in it**. The share of this package was not measured apart |

Off, there is a manifest and nothing else. On, nothing is read, watched or timed until a person asks.

### Found on the way {#p4e-057-found}

- **A .NET build that is up to date writes no generated sources**, whatever it is asked. So the button builds everything again and says so.
- **The details of a file took three lines of the window and hid the rest.** The picture showed it.
- **The bar above a generated file said that changes will be lost**, while the file could not be changed at all. It now says that it is read-only, and why.

### Sorite's own CLI {#p4e-057-cli}

Session 82, about who relies on a file being read-only, now that listed files are. 9 calls, none refused, 1.3 s, 7 KiB, no language server.

- **It helped.** One search gave all users of `is_read_only`. It showed that smart paste, colours, characters and the data tools ask it already, so none of them had to be changed, and that renames over generated files ask for approval by themselves.
- **Limits.** Two files over 256 KiB are left out of searches. One of them, `session.rs`, holds the edit itself, so I looked there without Sorite.

### Decided on the way {#p4e-057-decided}

- **AI agents cannot ask for the preprocessed source.** It holds the text of headers from anywhere on the computer.
- **Only the newest run of each build script is listed.** Cargo keeps the older ones, and nothing uses them. Their number is said.
- **System headers are one comment line each.** `stdio.h` alone is 306 lines.
- **The expansion and the preprocessed source use the artifact viewer** that compiler listings use.

### Left {#p4e-057-left}

- Comparing the output of two builds.
- The steps of a nested expansion: rust-analyzer gives the end result.
- What .NET generators make without a build, through the language server.
- The flags of `compile_commands.json` for the preprocessor.
- Target folders outside the open folder, and files of generators that were removed.
- C++ templates.

### Questions for the owner {#p4e-057-owner}

1. On or off by default? The package proposes on. Recommended: on. It does nothing until it is asked.
2. Next: the flags of CMake projects for the preprocessor, or comparing two builds? Recommended: the flags, because without them larger C and C++ projects stop at a missing header.

### Limits {#p4e-057-limits}

- Windows and macOS were not looked at by eye, and no screen reader was used.
- The frozen WebView shows none of the window.
- A time says only that a source is newer, not that the output would differ.

### CI, also for P4E-054 {#p4e-057-ci}

| Run | On | Result |
|---|---|---|
| [53275675964](https://github.com/rowan-smith/Sorite/actions/runs/53275675964), push | `2e11b8ec`, P4E-054 | macOS **was stopped at its time limit** after 15 minutes and is not verified. All else passed. |
| [53281738920](https://github.com/rowan-smith/Sorite/actions/runs/53281738920), extended, the first with the divided jobs | `21c7b3c6`, P4E-057 | four tests failed on Windows and seven on macOS, below. All else passed, also the WebView candidate on macOS, and no job reached its time limit. |
| [53281559057](https://github.com/rowan-smith/Sorite/actions/runs/53281559057), push | the same | passed on all three systems. It does not run the tests that failed above. |

The four on Windows, all of new extensions, and what was done:

- **Two tests of Generated Code** called a file out of date. Git writes text with Windows line ends there, so the test's own source no longer had the checksum that its compiler had written down. The answer was right and the files were wrong. What real tools wrote is now checked out byte for byte (`.gitattributes`).
- **The one of Snapshot Testing** looked for **Undo** while the change was still ending. The folder's watcher had already shown the new files. The test now waits for the change itself.
- **The one of Build Detective** starts a real Cargo build, which was still running after 15 s beside hundreds of other tests. That is how [the agent's build](#p4e-038-ci) behaves there, so it now runs alone like that one, with the same limit. **That it was only slow is likely and not shown**: the next run on Windows decides.

The seven on macOS are all core tests of Snapshot Testing. None of them had run there before. The first look at the folder found no snapshot at all.

- **Likely cause:** the tests wrote their files into a folder that was already open. When the index of the folder is ready by then, the list of files comes from it, and it learns of new files only from the system, which on macOS tells of them late. With the system's messages held back and the index ready, one of the seven failed in the same way on Linux. They now open the folder after the files are there. No limit was changed.
- **With that change they passed on macOS**, in [the next extended run](#p4e-004-ci).

## P4E-056: Memory Layout Explorer {#p4e-056}

2027-01-02. New bundled extension `sorite.memory-layout`, off until switched on.

### In short {#p4e-056-summary}

- **It shows how a type lies in memory**: size, alignment, the place of each field, and the bytes that nothing uses, as a map and as a list. [Guide](../guides/memory-layout.md).
- **The compiler is the source.** It is read from the debug information of a program of Rust, C or C++. Nothing is guessed from source, compiled or run.
- **The type at the caret** is one command away, and after the next build it is shown as it is and as it was.
- **Any target**: a program for another system is read and compared like one for this computer.
- No new dependency, process, network use, store or unsafe code. The readers were there already.

### What was asked and what shows it {#p4e-056-evidence}

One C++ file is built for five targets, and one Rust file for one. **Each has assertions on `sizeof`, `alignof` and `offsetof`, so the compilers themselves checked the numbers that the tests expect.** `tests/fixtures/src/layout.sh` builds them: Clang 18.1.3, GCC 13.3.0, rustc 1.97.0.

| Asked | Shown by |
|---|---|
| `repr(C)`, Rust's own order, packed, `align`, unions, generics, types without a size | `rust_types_lie_as_the_compiler_says` |
| Enum tags and variants, and enums without a tag of their own | `rust_enums_have_a_tag_and_their_variants` |
| Bit fields, base classes, virtual ones, unnamed parts, arrays without a length | `types_of_cpp_lie_as_each_target_has_them` |
| Different targets: Linux x86-64 and x86, Windows, macOS on ARM64 | the same test |
| No debug information, compressed, split, object files | `what_cannot_be_read_says_why` |
| Debug information of another build | `a_dsym_is_read_only_when_it_is_of_the_same_build`, and the first part of the next one |
| Comparing builds and targets | `a_type_is_looked_at_and_compared_with_the_build_before`, `two_programs_are_compared_and_both_are_read` |
| Hostile files | `damaged_files_do_no_harm`, 900 damaged programs |
| A map with a list that says the same | `a_type_is_a_list_of_fields_and_a_map_of_bytes`, `the_variant_that_is_chosen_is_on_the_map` |
| Off leaves nothing | `what_is_cancelled_closed_or_off_leaves_nothing`, and the window test |

### Cost {#p4e-056-cost}

Linux virtual machine, on a background lane. The program is a test program of Sorite with all debug information: 300 MB, 59,041 types.

| | |
|---|---|
| Listing all types, optimised build | 0.9 s |
| The same, unoptimised build | 6.3 s |
| Memory at the highest, optimised | 224 MB, most of it the debug information of the file, given back when it is read. About 20 MB stays for the list |
| The fields of one type | 70 to 75 ms |
| Comparing it with itself | 26 ms |

Off, there is a manifest and nothing else. On, nothing is read, watched or timed until a person asks.

### Found on the way {#p4e-056-found}

- **Windows lays out bit fields in another way, also with MinGW.** The same struct has 4 bytes on Linux and macOS and 8 there. The assertion in the fixture failed when it was built for Windows, which is how it was noticed.
- **Programs of Clang had no types at first.** Their debug information needs one more section to find where a unit begins.
- **A struct that only a `typedef` names was missing with Clang**, which writes the `typedef` first.
- **The tag of a Rust enum was called by its type**, `u32`. A test found it.

### Sorite's own CLI {#p4e-056-cli}

Session 83, about how a program that is looked at is found and shown. 4 calls, none refused, 1.0 s, 2 KiB, no language server.

- **It helped.** It showed every place where the Binary Explorer is called, and that Sorite remembers no program that was built last. So this window asks which one to read.
- **Limits.** The session ended at its 15 minutes before two more questions, because I left it open while writing. Both were answered by reading the code.

### Decided on the way {#p4e-056-decided}

- **No advice on a better order.** What another order would give is only known when it is compiled. Build it, and the comparison shows it.
- **Pointers of two words, such as `&str`, and tables of functions are not listed.** rustc describes them as types, and nobody wrote them.
- **The name at the caret is looked up by name**, without a language server. When a program has several types of one name, all are listed.
- **Sizes of .NET and Java types are not shown.** Their runtimes decide them, and that needs a running program.

### Left {#p4e-056-left}

- `.pdb` files of Windows. Without them, programs of Visual C++ and of Rust's usual Windows target show nothing.
- Compressed debug information, and `.dwo` files.
- The program to read, proposed from the run configuration instead of asked for.
- Runtime layouts of .NET, and memory of a program in the debugger.
- Where several types have one name, choosing by the line of the source.

### Questions for the owner {#p4e-056-owner}

1. On or off by default? The package proposes on. Recommended: on. It does nothing until it is asked.
2. Next: `.pdb` files, or proposing the program of the run configuration? Recommended: `.pdb` files, because Windows shows little without them. A reader for them would be a new dependency, which needs your approval first.

### Limits {#p4e-056-limits}

- Programs for Windows and macOS were read on Linux. The window was not looked at by eye there, and no screen reader was used.
- The frozen WebView shows none of the window.

### CI {#p4e-056-ci}

The push run [53287071946](https://github.com/rowan-smith/Sorite/actions/runs/53287071946) on `41c1e9cb` passed on all three systems.

## P4E-055: Crash Lab {#p4e-055}

2027-01-02. New bundled extension `sorite.crash-lab`, off until switched on. It is a reader. Nothing external is started, so the review that the package asks for before external tools is not needed for this part, and stays open for them.

### In short {#p4e-055-summary}

- **It shows what ended a program, its threads and their calls**, each with its source line. A click goes there. [Guide](../guides/crash-lab.md).
- **Three forms**: core files of Linux, minidumps, and the text of a Rust panic.
- **Only the same build is used.** Another one is refused by its build id, and the window says which program is needed.
- **Memory stays in the file.** The reader gives out no memory, registers or arguments, and nothing is copied, stored, sent or given to a model. A report can be copied without private paths and without what a panic said.
- No new dependency, process, network use, store or unsafe code.

### What was asked and what shows it {#p4e-055-evidence}

`tests/fixtures/src/crash.sh` makes a small program without frame pointers crash, and keeps the core file that Linux wrote and the minidump that LLDB wrote of it.

| Asked | Shown by |
|---|---|
| Core files and minidumps: threads, calls, cause, modules | `a_core_file_and_a_minidump_say_the_same`, with the calls that GDB and LLDB give |
| Minidumps of Windows: cause, place, program | `of_a_windows_program_the_cause_and_the_place_are_known`, on a file made by the test |
| Panic reports | `the_text_of_a_panic_has_its_stack`, `the_text_of_a_panic_finds_its_source` |
| Valid, mismatched and missing programs | `only_the_same_build_is_used`, `a_person_chooses_the_program`, `what_is_missing_is_said_in_the_stack` |
| Damaged files | `damage_is_an_answer`: about 200 cut ones, 800 with changed tables, 200 damaged programs |
| Source that is newer or elsewhere | `a_crash_is_read_with_its_program_and_its_source` |
| Secrets in memory | `nothing_of_the_memory_leaves`, `a_report_has_nothing_private` |
| Names in a file that lead outside | `a_crash_file_opens_nothing_outside_by_a_link` |
| Cancelling | `it_stops_when_it_is_told_to` |
| Off leaves nothing | `off_means_gone`, and the window test `a_crash_is_shown_and_leads_to_its_source` |
| Debugger scripts, fetching symbols | Cannot happen: there is no debugger and no network use |

**Compared with GDB 15 by hand**, on larger programs. Every thread had the same calls in the same order:

| Program | Threads | Calls |
|---|---|---|
| Sorite itself, unoptimised, 300 MB | 23 | 6 to 23 each |
| A Rust program that panicked, with the standard library's own build | 2 | 35 and 18 |
| A Rust program whose stack overflowed, through the signal handler | 2 | about 140 and 11 |

### Cost {#p4e-055-cost}

Linux virtual machine, on a background lane, unoptimised build: the core file of Sorite (513 MB, 23 threads, a program of 300 MB with all debug information) is read in 0.75 s, with 278 MB of memory at the highest. Most of that is the debug information, given back when it is read. The small one takes 1 ms. An optimised build was not measured. Off, there is a manifest and nothing else. On, nothing is read, watched or timed until a person asks.

### Found on the way {#p4e-055-found}

- **LLDB gives a loaded file the size of its first part only**, so nothing after it was found. Linux's own list of files is in the minidump too, and is used first.
- **LLDB writes the place in the program where others write the address that was used.** It is left out then, so that a wrong address is not shown.
- **The reason why a stack ends was cut off** in the list. It now also stands on top, in full. Looking at the picture showed it.
- **The environment of a program is in its core file.** The test files are made with an empty one, so nothing of the computer that made them is in them.

### Sorite's own CLI {#p4e-055-cli}

Session 84, on whether something already finds the source of a stack, or reads panics. 6 calls, 1 refused, 2.1 s, no language server.

- **It helped.** It found the reader of test results for Rust, which takes one line of a panic to mark a failed test. It is in the Rust extension, which another extension may not use, and it needs no stack. Both stay.
- **Refused once**: the outline of a new file. Files that Git does not know are not in its copy, and it said so at the start.

### Decided on the way {#p4e-055-decided}

- **A reader of our own, and no GDB or LLDB.** They run scripts that programs and folders can bring, and are not on most computers. The libraries that read tables and lines were already here.
- **Stacks are never guessed.** Debuggers can search the stack for numbers that look like calls. Here the stack ends and says what is missing.
- **Libraries of the system are read** where a core file says they were, only in the library folders of Linux and only when the id fits. Without the C library, the stack of every program that ends itself would stop at the first call.
- **"Changed since" goes by the time of the file.** Debug information can hold a checksum of each source file, which would be exact. That is left.

### Left {#p4e-055-left}

- Stacks through programs of Windows, and `.pdb` files for their names.
- Crash reports of macOS (`.ips`), ARM64 and 32-bit programs.
- Calls of .NET and Java programs, which their runtimes know.
- Values of variables. They are memory, so what may be shown needs a decision first.
- Separate debug files of Linux distributions, and packed crash files.
- Comparing two crashes, and the checksum of source files.
- A debugger from outside on a crash file, which needs the owner's review.

### Questions for the owner {#p4e-055-owner}

1. On or off by default? The package proposes on. Recommended: on. It does nothing until it is asked.
2. What next: stacks of Windows programs, or opening the crash file in an external debugger? Recommended: Windows, with a reader for `.pdb` files. That reader would be a new dependency, which needs your approval first, and Memory Layout would use it too.

### Limits {#p4e-055-limits}

- No minidump that Windows itself wrote was read. The test makes one by the published format.
- The window was not looked at by eye on Windows or macOS, and no screen reader was used.
- The frozen WebView shows none of the window.

### CI {#p4e-055-ci}

The push run [53291709406](https://github.com/rowan-smith/Sorite/actions/runs/53291709406) on `bfda1c0c` passed on all three systems. It does not run the tests that had failed [in the extended run before](#p4e-057-ci).

## P4E-004: Code Health {#p4e-004}

2027-01-02. New bundled extension `sorite.code-health`, off until switched on.

### In short {#p4e-004-summary}

- **It lists the files that deserve attention, with their reasons**: functions with many decisions, copied code, little coverage, and frequent changes. [Guide](../guides/code-health.md).
- **No score.** The order is the number of reasons, then changes, then decisions, and each reason is shown with its figure. Frequent changes alone are no reason.
- **Each figure says where it is from.** What is not known is said to be unknown, never shown as zero.
- **Two measures are new** and read from the syntax: [ADR 0125](../adr/0125-code-measures.md), proposed. Coverage and unused declarations are what Sorite already had.
- **It measures when asked.** No test, build or tool is run.

### What was asked and what shows it {#p4e-004-evidence}

| Asked for | Shown by |
|---|---|
| The expected files with the expected reasons | `code_health.rs` in the core: a project with a made history of 12 revisions, coverage and copies; files, order, reasons, figures and lines are compared |
| Unavailable is not zero | the same without a repository and without coverage; the figures in the window's model |
| Generated, vendored and test code left out | the same; tests come in by a setting |
| A file of limits that everybody shares | the same, also with three kinds of mistakes in it |
| Decisions | `measures.rs` in `ide-languages`, for eight languages |
| Copies are copies | `copies.rs`, compared with a search that tries every pair, on random texts |
| How often files changed | the Git provider's `files_are_counted_by_how_often_they_changed`, with renames and merges |
| Export, filter, lists | `code_health.rs` in the workbench |
| Off means gone; nothing by itself; cancel | `code_health.rs` in the core, and the window test |

### Cost {#p4e-004-cost}

Linux virtual machine with four cores, Sorite's own source (1,417 files, 22,701 functions, 278 pieces of copied code), optimised build without the window:

| | |
|---|---|
| One measure, in the background | 4.0 to 4.2 s, of which the history takes about 0.3 s |
| Longest time that it held up the owner thread | 0.3 ms |
| Memory | 61 MiB more at the highest, with one allocator arena; five measures after each other did not raise it further |
| Nothing measured | a manifest; nothing is read, watched or timed |
| Language servers and other processes | none, but for Git when the history is read |

The C library kept that memory after the extension was switched off. How much the allocator of the product gives back was not measured. An unoptimised build takes 8.8 s.

### Found on the way {#p4e-004-found}

- **Copies within code that repeats itself overlapped.** One line written thirty times was a copy of itself moved by one line. Overlapping places are now one.
- **Version control was asleep.** It starts when something needs it, so the first measure found no history. Measuring now wakes it and waits until it knows the repositories.
- **The list of contracts still named version control 1.4**, although this package made it 1.5. The full check found it.
- **A question "from the beginning" was sometimes answered with nothing.** Git reads `@0` as now and not as 1970. The product never asks that, but the contract allows it, and the test passed or failed by the second in which it ran. Such a question now sets no limit, and the test expects the first revision too.

### Sorite's own CLI {#p4e-004-cli}

Session 85, on what the window can lead to. Its program was older than the change. 7 calls, none refused, 1.5 s, 5 KiB, no language server. Six searches took 227 ms at the median and 388 ms at most, one outline 50 ms. Ready after 1.0 s with 3,949 files.

It helped: it showed that unused declarations are already a command whose results are in **Problems**, and that coverage is in the **Tests** window. So the figures lead there and no second list was made.

### Left {#p4e-004-left}

- A comparison with an earlier revision.
- Filters by project. There is one by path.
- Hot places from profiling as a reason.
- Measures of a language's own tools, as a second source that names itself.
- Copies with other names.
- Asking systems other than Git how often files changed.

### Questions for the owner {#p4e-004-owner}

1. On or off by default? The package proposes on. Recommended: on. It does nothing until it is asked.
2. Accept the two measures of [ADR 0125](../adr/0125-code-measures.md): decisions counted from the syntax and called approximate, and exact copies? Recommended: yes. Both are only used in this list.
3. Is the order right, with the number of reasons first? Recommended: yes.

### Limits {#p4e-004-limits}

- The list was not judged by people who know the projects. On Sorite itself 539 of 1,417 files had a reason, which is many; the order matters more than the length.
- The window was not looked at by eye on Windows or macOS, and no screen reader was used.
- The frozen WebView shows none of the window.

### CI {#p4e-004-ci}

| Run | On | Result |
|---|---|---|
| [53297618783](https://github.com/rowan-smith/Sorite/actions/runs/53297618783), push | `94205465` | passed on all three systems |
| [53297762501](https://github.com/rowan-smith/Sorite/actions/runs/53297762501), extended | the same | one window test failed on Windows. Everything else passed, also the preview host on macOS. |

- **Snapshot Testing is verified on macOS in its core**: the tests that failed there [before](#p4e-057-ci) passed.
- **Generated Code and Build Detective passed on Windows.** So the slow build was only slow.
- **The failure** was in the window test of Snapshot Testing. It read the file before **Undo** had ended, the same mistake as before in the other direction. It now waits for the undo itself. No limit and no assertion changed. The next extended run decides.

## P4E-008: Sorite Documentation {#p4e-008}

2027-01-02. New bundled extension `sorite.documentation`, off until switched on. Built in part.

### In short {#p4e-008-summary}

- **It compares documentation with what it is about**, when asked: links, comments, parameters and signatures. [Guide](../guides/documentation-checks.md).
- **The example of the owner is there**: a method whose signature changed while its documentation did not is listed with both signatures and both revisions. It is shown as a fact. That the documentation is wrong is never claimed.
- **Decision records** are listed with their states. A new one is written like the last ones, with its line in the list and the state of the one that it supersedes, as one change that Undo takes back.
- **A changelog** is made for any release, by what its tag reaches. It is a new text and is never committed.
- **Nothing was duplicated.** The preview and the documentation viewer stay as they are. Links are checked by the function that checks an open Markdown file, history comes through the version control contract, and declarations from the shared reader.

### What was asked and what shows it {#p4e-008-evidence}

| Asked for | Shown by |
|---|---|
| Every broken link, and none that is right | `documentation_checks.rs` in the core; Sorite's own source below |
| Missing documentation and wrong parameters, for each language | `doc_comments.rs` in `ide-languages`: Rust, TypeScript, C#, Java, and Python in three styles |
| A changed signature with the revisions; not for new words or a new layout; also before it is committed | the same suite of the core, on a made history |
| Decision records: number, state, next one, supersede, list | `records.rs`, and the core suite for the change |
| Changelog | `changelog.rs`, with a branch that is older than the tag and was merged after it; the text in the workbench |
| Coverage by folder, without a score | `documentation_checks.rs` in the workbench |
| Off means gone; nothing by itself; cancel | the core suite, and the window test |

### Sorite's own source {#p4e-008-own}

Linux virtual machine with four cores, unoptimised build, while a full check was running on it:

| | |
|---|---|
| Files | 505 pages with 5,340 links and 1,112 files of code, in 10.8 s |
| Broken links | 1, in a file made for a test. 171 links begin with `/` and lead to the website |
| Documented | 11,482 of 15,721 declarations that others can use |
| History | 500 files in about 90 s, two at a time. 524 more had changed and were named as not compared |
| Signature changed after the documentation | 103 functions. The 25 that were looked at are right |
| Longest time that it held up the owner thread | 13 ms, on that busy machine |

One file takes Git 0.13 to 0.36 s. One after another, 183 files took 84 s, so up to four are compared at a time, on half of the processors at most. Memory and an optimised build were not measured.

### Sorite's own CLI {#p4e-008-cli}

Session 86, on what there is to read documentation with. Its program was older than the change. 8 calls, none refused, 2.9 s, 4 KiB, no language server. Seven searches took 401 ms at the median and 616 ms at most, one outline 63 ms. Ready after 1.2 s with 3,958 files.

It helped: it showed that the Markdown reader already finds broken links and missing anchors in an open file, and that nothing read documentation comments.

### Left {#p4e-008-left}

- **AsciiDoc.** It needs a renderer, which is a new dependency or an installed tool.
- **Previews of OpenAPI documentation**, with [P4E-017](#p4e-017).
- From a name in the documentation to the symbol, and from a symbol to the pages that name it.
- Findings as problems in the editor. They are in the window only, apart from the links of an open Markdown file.
- Trying links to the web, when asked and with consent.
- Comparing with the history for systems other than Git.

### CI {#p4e-008-ci}

| Run | On | Result |
|---|---|---|
| [53302638962](https://github.com/rowan-smith/Sorite/actions/runs/53302638962), push | `6e442cdc` | one window test failed on Linux. Everything else passed, the preview host on macOS too |

**The failure** was in the window test of the Hex Editor, `a_file_is_looked_through_as_bytes`. It went to the end of a file and looked for the last byte after two frames. That part of the file is read on a worker, and until it is there the window shows the offset without a value, as it should. So it is a race in the test and no fault of the editor. The test now waits until the byte is there. No limit and no assertion changed.

### Questions for the owner {#p4e-008-owner}

1. On or off by default? The package proposes on. Recommended: on. It does nothing until it is asked.
2. Is the Markdown preview to become part of it? Recommended: no. It is on for everybody and works without this.
3. How is AsciiDoc to be drawn? Recommended: decide it when somebody needs it.

## P4E-015: Sorite EF Core {#p4e-015}

2027-01-02. New bundled extension `sorite.dotnet.efcore`, off until switched on. Everything that needs no database is built. **This is an owner stop.**

### In short {#p4e-015-summary}

- **It shows migrations and what each step can do to stored data**, and the model with its keys, indexes and relations, from the source alone. [Guide](../guides/entity-framework.md).
- **The framework's tool does the rest**: add, compare, SQL, remove, a program with the migrations, and what the context connects to. The commands are shown before they run.
- **Source changes are reviewed.** The tool writes in a copy. Nothing comes into the folder that was not accepted.
- **No database is changed**, and there is no operation for it. Which migrations a database has is said to be unknown.
- **The diagram is the one of Sorite Architecture.** No second graph engine.
- The contract for migration tools is provisional, 0.1: [ADR 0127](../adr/0127-migration-providers.md), proposed.

### What was asked and what shows it {#p4e-015-evidence}

| Asked for | Shown by |
|---|---|
| Contexts, separate migration projects, startup projects, factories, versions, local and global tool | `migrations.rs` in the core and in the .NET module |
| Migrations, steps and risks, also hand-written SQL | `migrations.rs` of the .NET module, on files that the real tool wrote |
| The whole model: keys, owned types, inheritance, indexes, relations | the same, for SQLite, SQL Server and PostgreSQL |
| Add, remove, compare, SQL, program, describe with the real tool | `the_real_tool_does_all_of_it`, a test that needs the SDK and nuget.org. CI runs it with the .NET 10 SDK |
| An untrusted folder runs nothing; unsaved files are refused; stop; off means gone | the core suite, with a script in the place of the tool |
| Passwords are taken out | the core suite and the real tool, whose context has one |
| What runs is said again when the question changes | `migrations.rs` in the workbench |
| Dialog, review, file that goes, statements as a document | the window test |

Not shown, of the tests that the package asks for: everything about applying, going back and comparing with a database, because none of it is built.

### Faults that were found on the way {#p4e-015-found}

- **The first migration could not be kept.** Its folder did not exist, and a proposal refused the files in it. Found with the real tool. A proposal made from a copy now brings the folders that it needs. Package changes use the same function.
- **A reviewed change that takes files away could not be applied from the ordinary review**, which shows edits only. It was refused, so nothing was lost. Such a change now opens in the Refactoring Preview, which shows file operations too.
- Reading waited for ever when the projects changed at the wrong moment, and the copy was still there when the end of a run was told. Both were in new code.

### Costs {#p4e-015-costs}

Linux virtual machine with four cores, unoptimised build:

| | |
|---|---|
| Reading 500 migrations (200 MB of source, most of it copies of the model), a model of 300 entities and 5,000 other files | 1.0 s the first time, 0.6 s again |
| Longest time that it held up the owner thread | 3.7 ms |
| Add, with the copy, a restore and a build, real tool, two small projects | 11 s |
| Another question to the tool, in place | 5 to 12 s. The tool alone, without the restore and the build, takes 1.4 to 2.1 s |
| A program with the migrations | 24 s |
| Switched off, or on and not asked | nothing is read, watched, run or kept |

The source of that first line was made for the measurement. Memory and an optimised build were not measured.

### Sorite's own CLI {#p4e-015-cli}

Session 87, on what there is to build on. 11 calls, one refused (a search that named a file as its folder), 2.1 s, 16 KiB, no language server. Six searches took 276 ms at the median and 690 ms at most, five outlines 65 and 71 ms. Ready after 1.2 s with 3,974 files.

It helped: it led to the functions that copy a project, compare it and make a proposal of it, and to the consent of the project generators.

### Left {#p4e-015-left}

- Applying, going back, which migrations a database has, comparing with a database, and making classes from one. They wait for the decision on databases.
- The model of the source as it is now, by running the context. Today the last migration's model is shown.
- Properties inside the boxes of the diagram. From an entity of the list to its class.
- Commands in the menu of a project or a context. Reading again by itself when files change.
- EF Core 6 to 9 and 11, MySQL, and the real tool on Windows and macOS.

### Questions for the owner {#p4e-015-owner}

1. Is the package accepted without its database parts, and is it on or off by default? The package says on. Recommended: accept, and on. It reads only when asked.
2. May applying and going back use the connection of the project itself, under the rules of ADR 0127, before Sorite has database services? Recommended: yes, as a package of its own with a human review of its safety.
3. Is ADR 0127 accepted for what is built?
4. The module id `sorite.efcore` of older plans becomes `sorite.dotnet.efcore`, and the category is the existing `frameworks` and not a new one. Is that right? Recommended: yes.

## P4E-031: Sorite React Explorer {#p4e-031}

2027-01-02. New bundled extension `sorite.react`, off until switched on. The static part is built. What runs code of the project is not built and waits for the owner.

### In short {#p4e-031-summary}

- **One window says how components belong together**: a tree from what is shown first, a list of all, and the contexts. For one component: props with types and defaults, hooks, what it uses, who uses it, routes and stories. [Guide](../guides/react.md).
- **It reads the source.** No language server, no Storybook, no application and no installation is needed.
- **What is not known is named**, with the reason: a component chosen when the program runs, a type of a package.
- **The diagram is the one of Sorite Architecture**, as for migrations and dependency injection.
- **The contract has no word of React**, so that Angular, Vue and Blazor can use it: [ADR 0128](../adr/0128-components-of-a-user-interface.md), proposed.

### What was asked and what shows it {#p4e-031-evidence}

| Asked for | Shown by |
|---|---|
| Ways to write a component, `memo`, `forwardRef`, `lazy`, `styled`, classes | 9 tests of the React module |
| Props from types, patterns and defaults, also of types in other files | the same, and `components.rs` in the core |
| Other names, files that give on, `tsconfig` paths, workspace packages, circles | `components.rs` in the core, 6 tests |
| Conditional, repeated and handed on uses; hooks; contexts; routes; stories | both |
| Going to a place, the component at the caret, a file that changed | core suite and window test |
| Off means gone | core suite and window test |
| A real project | see below |

Not shown, of the tests that the package asks for: preview messages, the observed tree, profiling and stale builds, because none of it is built.

**A real project.** The sources of `ra-ui-materialui` 5.15.9 from npm, 531 files, read and not run: 1,909 components with those of its tests and stories, and 11,198 uses. 8,043 lead to a component of the package, 3,133 to one of another package, 14 to a context, and 8 are unknown because the program chooses them while it runs. 375 components also take types that are named and not read, most of them those of `styled` and of other packages.

### Faults that were found on the way {#p4e-031-found}

- **Files beside `src` were left out without a word**, such as a `stories` folder or an entry file in the root. The project model gives a project its source folders, and the scan took only those. The window test found it. Components are now read from the whole folder of the project; what the other framework facts are read from did not change.
- **Names got lost behind a file that gives on many others.** The limit counted all files that were tried, and not the length of the way. 485 uses of the real project were unknown because of this and of the next one. Now it is 8.
- Components that show nothing (`() => null`) or only what they are given were not taken for components, and components that come in as a prop were called undeclared.

### Costs {#p4e-031-costs}

Linux virtual machine with four cores, unoptimised build, the real project above:

| | |
|---|---|
| Framework facts alone, extension off | 1.8 s |
| With the components, extension on | 4.7 s, and the same again |
| Longest time that it held up the owner thread, on and off | 21 ms and 16 ms |
| On and not asked | nothing is read, watched, run or kept |

Memory and an optimised build were not measured.

### CI {#p4e-031-ci}

Run [53314271868](https://github.com/rowan-smith/Sorite/actions/runs/53314271868), push, on `a71e321d`, for this package and [P4E-015](#p4e-015). The Rust jobs of Linux, macOS and Windows, the window tests, the WebView, the preview host on Linux and the extension host on Linux and Windows passed. **Not verified**: the extension host on macOS, because GitHub gave it no machine ("The job was not acquired by Runner"). The preview hosts on Windows and macOS passed later in the same run.

### Sorite's own CLI {#p4e-031-cli}

Session 88, on what there is to build on. 9 calls, none refused, 0.9 s, 8 KiB, no language server. Eight searches took 94 ms at the median and 224 ms at most, one outline 47 ms. Ready after 1.2 s with 4,004 files.

It helped: it showed that the React module knew components and routes but no uses and no props, that nothing read stories, and where the dependency injection joins its facts. The same place is used here.

### Left {#p4e-031-left}

- **Preview of a component and the view into a running application**, with the profiler. They run code of the project and wait for the owner.
- Routes that a folder stands for (Next.js), contexts behind a hook of the project, types that the language computes.
- One framework for a project. In one with React and Vue only one is shown.
- Components that use each other in a circle, and nobody else uses, stand in **All** and not in **Tree**.
- Reading again by itself when files change.

### Questions for the owner {#p4e-031-owner}

1. On or off by default? The package says on. Recommended: on. It reads only when asked.
2. Is ADR 0128 accepted for what is built, so that Angular, Vue and Blazor may use the contract? Recommended: yes. Until then they come after other packages.
3. May previews be built under decision 6 of ADR 0128, beginning with the project's own Storybook? Recommended: yes, as a package of its own with a human review of its safety.

## P4E-045: Sorite CSS Explorer {#p4e-045}

2027-01-02. New bundled extension `sorite.css-explorer`, off until switched on. Built but for the optional link to the computed styles of a browser.

### In short {#p4e-045-summary}

- **One window brings the style sheets of a folder together**: variables with their values, conditions and readers; classes with who names them; imports; layers and conditions. [Guide](../guides/css-explorer.md).
- **A variable is renamed everywhere** in style sheets, pages and code, as a change that the person reviews first.
- **It reads the source.** No compiler, no browser, no language server and no configuration of Tailwind is run. No dependency was added.
- **It says what it does not know**: a name that code can put together, a value that is not found here, a sheet that cannot be read to its end.

### What was asked and what shows it {#p4e-045-evidence}

| Asked for | Shown by |
|---|---|
| Variables, scopes, layers, conditions and imports of CSS, SCSS and Less | 9 tests of `ide-languages`, 7 of the core (`stylesheets.rs`) |
| Where variables come from, chains and what is used otherwise | core suite |
| Classes in pages, code and CSS modules; names that code puts together | both |
| Colour samples and groups | workbench suite, pictures |
| Reviewed rename; refused for a taken name, an argument with this name, a changed file | core suite, window test |
| The name at the caret | core suite, window test |
| Variables and classes of Tailwind CSS 4 (`@theme`) | `ide-languages` and core suites |
| Off means gone | core suite and window test |

The window test opens the window, filters, goes to a place, asks for the name at the caret, is refused a taken name, and sees the changes of a rename before anything is written.

**Real packages**, from npm, read and not run:

| | Sheets | Values of variables | Variables | Classes | Time |
|---|---|---|---|---|---|
| Bootstrap 5.3.3 | 99 | 4,530 | 1,550 | 2,055 | 0.6 s |
| daisyUI 5.0.0 | 109 | 8,866 | 160 | 3,181 | 0.4 s |
| Primer CSS 21.5.1 | 191 | 21,461 | 1,066 | 2,872 | 0.5 s |
| Semantic UI Less 2.5.0 | 48 | 93 | 93 | 311 | 0.4 s |

All imports of the first three were found or lead to packages. Semantic UI Less has 46 imports of a `theme.config` that its user has to write, and the window says that they are missing. The three variables of Bootstrap without a value, such as `--bs-body-text-align`, are ones that Bootstrap leaves to its user. The 128 of Primer come from another package.

### Faults that were found on the way {#p4e-045-found}

- **A sheet in one long line took more than a minute.** Each place was counted from the beginning of its line, and daisyUI has a file of 726 kB in one line. Places now come from a table, and the same package takes 0.4 s. A test reads and renames in a line with 20,000 uses.
- A rename said nothing in a test when a file had changed. The program was right: the test did not look at the events that the waiting itself returned. The test was corrected.

### Costs {#p4e-045-costs}

Linux virtual machine with four cores, unoptimised build, other work beside it:

| | |
|---|---|
| The packages above | 0.4 to 0.7 s |
| Longest time that it held up the owner thread | 11 ms |
| On and not asked | nothing is read, watched, run or kept |
| Limits | 5,000 sheets, 20,000 pages, 2 MiB for a file, 500 files for a rename |

Memory and an optimised build were not measured.

### CI {#p4e-045-ci}

Run [53320482252](https://github.com/rowan-smith/Sorite/actions/runs/53320482252), push, on `bce17aeb`: every job passed on Linux, macOS and Windows, with the preview hosts and the extension hosts of all three.

### Sorite's own CLI {#p4e-045-cli}

Session 89, on what there is to build on. 9 calls, none refused, 2.1 s, 9 KiB, no language server. Seven searches took 298 ms at the median and 556 ms at most, two outlines up to 104 ms, while a full check ran beside it. Ready after 1.4 s with 4,022 files.

It helped: it led to the way in which Sorite Documentation reads a folder in one background job, which is used here too, and it showed that nothing in Sorite read CSS beyond colouring.

### Left {#p4e-045-left}

- **Computed styles of a running page.** Optional in the package. They need the approved preview of a page.
- `tailwind.config.js` of Tailwind CSS 3: it is a program, and it is not run.
- Mixins, loops and functions of SCSS and Less are not run.
- Renaming classes. Code can put their names together, so a rename could not be sure.
- Reading again by itself when files change.
- Which rule wins for an element is not said, and is not claimed.

### Questions for the owner {#p4e-045-owner}

1. On or off by default? The package says on. Recommended: on. It reads only when asked.
2. Is Tailwind CSS 4 with its `@theme` enough at first? Recommended: yes. Reading a `tailwind.config.js` means running code of the project, and would be a decision of its own.

## P4E-046: Sorite Accessibility Lens {#p4e-046}

2027-01-02. New bundled extension `sorite.accessibility-lens`, off until switched on. Built for the source of HTML, Vue, Svelte and JSX. The optional audit of a running page is not built and waits for the owner.

### In short {#p4e-046-summary}

- **The editor says what is wrong while a file is written**: missing names, labels and texts, wrong ARIA, hidden places that the keyboard still reaches, weak contrast. 26 rules. [Guide](../guides/accessibility-lens.md).
- **A whole folder is looked at when asked**, and compared with the last look: what is new, and what is gone. The result opens as a text with the version of the rules.
- **Fixes and permissions are reviewed changes.** A finding may stay when a comment at the element says why. Without a reason the comment does not count.
- **What is not known is not said.** An expression, a component or a template can give anything, and then there is no finding, or one that says to have a look. There is no score, and nothing is certified.
- No dependency was added, and no tool is run. The rules are written here, after the rules that the W3C publishes.

### What was asked and what shows it {#p4e-046-evidence}

| Asked for | Shown by |
|---|---|
| Names, labels, alternative texts, headings, roles and attributes, keyboard | 11 tests of `ide-languages`, the cases of the W3C below |
| Contrast only when both colours are known | `ide-languages` |
| HTML and templates, Vue, Svelte, React | `ide-languages`, 4 tests of the JavaScript module |
| Problems, marks in the editor, severity and hiding by settings | core suite (`accessibility.rs`), window test |
| Sure findings apart from those to look at | core and workbench suites |
| Reviewed fixes; a reason to let something stay | core suite, window test |
| Two looks compared; a text with the version of the rules | core suite |
| Each rule is explained, with its criterion and a link | a test that the guide has every rule |
| Off means gone | core suite and window test |

**The examples of the W3C.** The rules were tried with the 432 pages that the W3C publishes for the 28 of its rules that fit, as data and not as a part of Sorite. They are the only check here that was not written by who wrote the rules.

| Of the 432 pages | Number |
|---|---|
| With a fault, and Sorite is sure of it | 130 |
| With a fault, and Sorite asks to have a look | 7 |
| With a fault, and nothing is said | 14 |
| Without a fault, and nothing is said | 276 |
| Without a fault, and Sorite asks to have a look | 5 |
| Without a fault, and Sorite is sure of one | 0 |

- **What is missed**: 6 pages whose colours are in a style sheet or a script, 4 with an area that only scrolls by the mouse, a frame that is taken out of the order of the keyboard, a video without captions, a label that is hidden by a style sheet or given by a script.
- **The zero is no proof.** The first run missed 23 and had 4 false alarms. The rules were then corrected with the same pages, so the pages no longer are an independent check of them.

**Published projects**, read and not run:

| Project | Files | Found | Time |
|---|---|---|---|
| sveltestrap 7.2.0 | 256 Svelte | 4 clicks without the keyboard, to look at | 0.15 s |
| create-next-app 16.5.3 | JSX | nothing | 0.4 s |
| element-plus 2.14.10 | compiled JavaScript | nothing | 2.3 s, before files without elements were passed over |
| flowbite-svelte 1.33.1 | 183 Svelte | nothing | 0.1 s |
| govuk-frontend 6.6.0 | 293 HTML | nothing | 0.25 s |
| html5-boilerplate 9.0.1 | HTML | no language, no title: both true, it is a page to be filled | below 0.1 s |
| primevue 5.0.7 | 416 Vue | nothing | 1.0 s |
| element-ui 2.15.14 | 102 Vue | 14 buttons and 3 fields without a name, 2 missing states, 45 clicks without the keyboard | 0.5 s |
| gentelella 4.2.2 | 118 HTML | 6 weak contrasts, 4 headings out of order | 0.5 s |
| startbootstrap-sb-admin-2 4.1.4 | 14 HTML | 58 buttons, 26 links and 11 images without a text, 57 ids that do not exist, 9 headings, 2 ids twice | 0.1 s |

- The times are of a build without optimisation, for the whole folder on a worker.
- **Two kinds of false alarm came out here and not in the cases of the W3C.** Closed dialogs of Bootstrap (`aria-hidden` and a class that takes them out of sight) gave 65 sure findings in the last two projects. And the outermost element of a Vue component can get its name where the component is used. The first is not reported any more, the second only asks to have a look. Both have a test.
- Samples of each kind were read by hand, not all findings.

### Costs {#p4e-046-costs}

- **Off**: the manifest and nothing else. No thread, no window, no reading of files, as for the other extensions.
- **On**: an open file is looked at after a pause, one file at a time, on the workers that are there.
- **A whole folder** only when asked, on a worker, and it can be stopped. The thread of the window was kept for 16 ms at most in the projects above, which is to take the result over.
- No process, index or cache was added. The reader of JSX is the parser that the JavaScript module has.
- Memory was not measured for this package alone.

### Sorite's own CLI {#p4e-046-cli}

Session 90, for the next package, on what there is for tests that Cucumber runs. 12 calls, none refused, 2.8 s, 6 KiB, no language server. Eleven searches took 236 ms at the median and 673 ms at most, one outline 81 ms, while a full check ran beside it. Ready after 1.9 s with 4,055 files.

It helped: nothing in Sorite knows Gherkin, tests are found by the task providers of the languages, and **four modules each read JUnit reports with code of their own** (C++, Java, JavaScript, Python, the last one twice). Cucumber writes such reports too, so a fifth reader would be wrong. It did not help that a search for a name which is only guessed finds nothing and does not say what is close: six of eleven searches were empty.

### CI {#p4e-046-ci}

Run [53326582890](https://github.com/rowan-smith/Sorite/actions/runs/53326582890), push, on `0146131d`: every job that a push starts passed on Linux, macOS and Windows, with the preview hosts and the extension hosts of all three. On Windows a push builds and checks; its tests run in the extended tier.

### Left {#p4e-046-left}

- **An audit of a running page.** Optional in the package. It needs the approved preview, and a tool for the page or rules of its own.
- Contrast with the colours of style sheets. Which rule wins is decided by the page.
- Templates of Angular, Razor, Astro and Blazor. They can use the same contract when their packages are built.
- What a component of the project shows. React Explorer knows some of it, but the two do not ask each other.
- Markdown and its images.
- Nothing was tried with a screen reader by a person. This stays with the checks by hand of FINAL-000.

### Questions for the owner {#p4e-046-owner}

1. On or off by default? The package says on. Recommended: on. It says nothing about files without elements.
2. Are rules that are written for Sorite, after those of the W3C, right? Recommended: yes. Nothing of axe-core (MPL-2.0) or another tool is included, so there is no licence to decide.
3. Are HTML, Vue, Svelte and JSX enough at first? Recommended: yes.
4. Shall an audit of a running page be planned? Recommended: later and as a package of its own, when the previews of ADR 0128 are decided.

## P4E-060: Sorite Cucumber / Gherkin {#p4e-060}

2027-01-02. New bundled extension `sorite.gherkin`, off until switched on. It reads feature files and the step definitions behind them. Running single scenarios from Sorite is not built, see [what is left](#p4e-060-left).

### In short {#p4e-060-summary}

- **Feature files** have colours, folding, an outline, tables that are put in order, checks and help while writing, in all 80 languages of Cucumber. [Guide](../guides/gherkin.md).
- **From a step to its definition and back**, for Cucumber.js, Cucumber-JVM, Reqnroll and SpecFlow, behave and pytest-bdd. The steps of a scenario with examples are tried with the values of each row.
- **A missing step is written as a reviewed change**, beside the other steps of the project, in its language.
- **The Steps window** lists what is to do, what is not known, features, definitions, unused ones and tags.
- **Missing is said only when it is known**: the project has definitions, and each of them could be read. Otherwise the step is not marked, and the window says why.
- It reads source only. Nothing runs, and it works in a folder that is not trusted.

### What was asked and what shows it {#p4e-060-evidence}

| Asked for | Shown by |
|---|---|
| Features, rules, backgrounds, scenarios, examples, tags, tables, texts, languages | 15 tests of `ide-lang-gherkin`, Cucumber's own examples below |
| Examples worked out, with a limit | the same |
| Cucumber expressions and regular expressions, per tool | `ide-lang-gherkin`, step tests of four language modules |
| Missing, ambiguous and unused, only when enough is known | core suite (`gherkin.rs`, 7 tests), workbench suite |
| From step to definition and back; new definitions as a reviewed change | core suite, window test |
| Off means gone; nothing is read before it is needed | core suite, window test |
| Run scenarios and bring results to the lines | **not built** |

**Cucumber's own kit.** The Cucumber project publishes 52 feature files with the messages that a right tool has to give. They are read here as data.

| Compared | Result |
|---|---|
| Files, examples worked out, steps, definitions | 52 files, 124 scenarios with their examples, 232 steps and 100 definitions, all as the kit says |
| Steps that Cucumber ran (one definition) | 148 the same, 4 not read because they stand in a Markdown file |
| Steps with several definitions | 10, all the same |
| Steps without a definition | 17 called missing. 17 more: only another example of the kit defines them, and this is said. 1 found with a remark, because its kind of parameter is defined nowhere |
| Steps that Cucumber did not reach | 2, found here |

**A real project.** behave 1.3.3 has 231 feature files and 314 definitions, with its own examples in other folders. Nothing of it was run. 4,110 steps have a definition, 2 are called missing, and both are missing on purpose. The first try called 57 missing. That showed two gaps, now closed with tests:

- behave also takes `'''` around a text, which Cucumber does not. Lines of such texts were taken for steps.
- `environment.py` can choose how the patterns of the whole folder are written.

The kit and behave were used while the rules were written, so they are no independent check any more.

### Costs {#p4e-060-costs}

- **Off**: the manifest and nothing else.
- **On**: nothing is read until a feature file is open or the window is shown. Then one worker reads, and only changed files are read again.
- Times of a build without optimisation, and how long the thread of the window was kept at most:

| Folder | First | Again | Kept the window |
|---|---|---|---|
| Kit, 52 files | 25 ms | 13 ms | 2 ms |
| behave, 231 files, 314 definitions | 0.44 s | 0.12 s | 1 ms |
| Made up: 1,000 files, 20,000 steps, 2,000 definitions | 1.2 s | 1.1 s | 2 ms |

- The made-up folder took more than 50 s at first, because each step was tried with each definition. Definitions are now found by the words they begin with.
- There are limits on files, definitions, sizes and cases, and the window says when one is reached.
- No process and no dependency was added. The index lives as long as the extension is on. Its memory was not measured.

### Sorite's own CLI {#p4e-060-cli}

Session 91, for the next package, on what there is for translation files. 13 calls, none refused, 2.5 s, 9 KiB, no language server. Twelve searches took 196 ms at the median and 412 ms at most, one outline 52 ms, while Clippy ran beside it. Ready after 1.3 s with 4,081 files.

It helped: nothing in Sorite knows translation files yet, and XML is read by one library in the C++, .NET and Java modules, which also says where each part stands. So no dependency is needed to change one entry of a `.resx` file and leave the rest. It did not help with searches for a pattern (`\.properties`): the text is taken as it is, and seven of twelve searches were empty.

### Left {#p4e-060-left}

- **Running a scenario or a tag, and bringing results to the lines of the steps.** Reqnroll and pytest-bdd make ordinary tests, which the Tests window should show. This was not tried with the real tools. Cucumber.js, Cucumber-JVM and behave need their own runs and reports. Trying them means running tools of others, which is asked below. Four modules read JUnit reports already, and a fifth reader should not be written.
- The first step file of a project. Sorite adds to a file that is there.
- Definitions in Kotlin, Ruby, Go, Rust and PHP, and those that come from a package.
- Which folders Cucumber takes its steps from, and the scopes of Reqnroll.
- Feature files in Markdown (`.feature.md`).
- Renaming a step together with its definition, or a column of the examples.

### Questions for the owner {#p4e-060-owner}

1. On or off by default? The package says on. Recommended: on. Nothing is read in a folder without feature files.
2. The package asks for a maintained parser. The published ones stop at the first fault, which does not suit a file that is being written, and would be a new dependency. So the reader is written here and compared with Cucumber's kit. The words of the 80 languages are Cucumber's table (MIT, its licence is beside it). Is this right? Recommended: yes.
3. May Cucumber.js, behave, pytest-bdd and Reqnroll be installed and run in the test environment, to build and prove the running of scenarios? Recommended: yes, as a second part.

## P4E-022: Sorite Localization {#p4e-022}

2027-01-02. New bundled extension `sorite.localization`, off until switched on. It reads the translation files of a folder, compares the languages and changes them after a review. No text is sent anywhere, and nothing runs.

### In short {#p4e-022-summary}

- **Five formats**: .NET resources, JSON (also nested, and `.arb`), gettext, Java properties and Android. [Guide](../guides/localization.md).
- **The Translations window** shows one language beside the one that all are compared with, and lists what is missing, what does not fit, what no source asks for and what no file has.
- **Checks** of placeholders and plural forms, each by the rules of its format. A text of a wider language (`de` for `de-AT`) counts.
- **From a key to its texts and back.** A key between quotes is answered here. A name such as `Texts.Title` stays with the language server, and a command of its own goes to the text.
- **Reviewed changes**: write a text, add, rename and remove a key, add a language. The rest of a file stays byte for byte.
- **What is found in sources is called that.** It comes from their text and not from a compiler. Keys that are put together while a program runs are counted and named as not known.

### What was asked and what shows it {#p4e-022-evidence}

| Asked for | Shown by |
|---|---|
| Formats, with order, comments, escapes and line ends kept | 13 tests of `ide-localization`, real projects below |
| Table, languages, fallback, missing, twice, empty | the same, workbench suite |
| Placeholders and plural forms per format | the same |
| Navigation, dynamic lookups not known | core suite (`localization.rs`, 6 tests) |
| Rename, new language, entries as reviewed changes; unsafe ones are refused | core suite, window test |
| Off means gone; nothing is read before it is needed | core suite, window test |
| Import and export with a preview | **not built**, see [what is left](#p4e-022-left) |

**Real projects.** Their files were read as data, and nothing of them was run. Each text was written again as it is, in all files of every sample, and no text changed by it.

| Project | Files | Found |
|---|---|---|
| Django 5.1.4 (gettext) | 1,258 | 251 texts with another number of plural forms than their file says, 1 wrong placeholder (a file that is wrong on purpose) |
| Wagtail 6.3.1 (gettext) | 1,025 | 43,240 missing |
| Home Assistant 2024.12.5 (JSON) | 28,683 | 309,471 missing, 179 empty, 45 that only one language has, 84 placeholders |
| React Native 0.76.5 (Android) | 68 | 190 missing |
| Hibernate Validator 8.0.1 (Java) | 26 | 154 missing, 1 wrong placeholder, which is a fault of its Dutch text |
| Spring Security 6.4.2 (Java) | 18 | 35 missing |

The rules were corrected with these files, so they are no independent check any more. The plural forms were compared with the table of the Unicode CLDR 48. The 84 placeholders in Home Assistant were not looked at one by one.

### Costs {#p4e-022-costs}

- **Off**: the manifest and nothing else.
- **On**: nothing is read until a translation file is open or the window is shown. Then one worker reads, and only changed files are read again. Folders with translations are watched, 200 at most.
- A whole folder with its sources, in a build without optimisation. The memory is that of the whole test program:

| Folder | First | Again | Memory |
|---|---|---|---|
| Django, 1,259 files, 207 sources that ask | 1.3 to 2.1 s | 0.6 s | 108 to 166 MiB |
| Wagtail, 1,025 files, 461 sources | 1.9 s | 0.8 s | 179 to 216 MiB |
| React Native, 68 files, 39 sources | 0.4 to 0.5 s | 0.05 s | no more than 4 MiB |
| Home Assistant, stopped at the limit of 5,000 files | 10.7 s | 1.4 s | 220 to 476 MiB |

- The thread of the window was not kept longer than when nothing is read (up to 20 ms in this build, 44 ms once with Home Assistant).
- The memory of very large folders is the price of keeping every text. The limit is 5,000 files and 64 MiB, and the window says when it is reached. This was measured while other builds ran.
- No process was added, and no dependency that Sorite did not have.

### Sorite's own CLI {#p4e-022-cli}

Session 92, for the next package, on what there is for Protobuf. 10 calls, none refused, 1.4 s, 37 KiB, no language server. Eight searches took 192 ms at the median and 297 ms at most, one outline 40 ms, one reading 57 ms, while the full check of P4E-060 ran beside it. Ready after 1.3 s with 4,098 files.

It helped: `crates/ide-languages/src/contracts.rs` reads the declarations of `.proto` files already and links them to generated code by the mark of the generator. Protobuf has to build on this and not read the files a second time. It did not help with the word `protoc` in the documents: every line with "protocol" came too, because a search takes part of a word and has no choice for whole words.

### Left {#p4e-022-left}

- Import and export, as CSV or XLIFF, with a preview of conflicts.
- PHP arrays, YAML, XLIFF and the files of iOS.
- Moving a nested JSON key to another parent. A rename that needs this is refused.
- A key that a tool of .NET writes into a class: refused now, because the tool has to run.
- Apostrophes in Java messages and in Android texts, which change what a text says.
- An answer from the compiler for names such as `Texts.Title`, instead of their text. This needs a language server.

### Questions for the owner {#p4e-022-owner}

1. On or off by default? The package says on. Recommended: on. Nothing is read in a folder until a translation file is open.
2. The five formats are read by Sorite's own code, with the XML and JSON libraries that are there. Is this right, rather than new dependencies? Recommended: yes, because published readers do not keep comments, order and escapes.
3. The package asks for import and export. May this wait until somebody needs it? Recommended: yes.
