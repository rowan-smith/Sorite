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
