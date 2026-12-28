# 0108: .NET intelligence architecture

- Status: Proposed. Stage 1 accepted by the owner on 2026-12-23 ([results](#stage-1-results)); csharp-ls stays the default. Stage 2 approved the same day as a bounded experiment and carried out ([results](#stage-2-results)). Accepted by the owner on 2026-12-23 as a successful bounded experiment: csharp-ls stays the default, and the Roslyn server with its extension stays experimental and opt-in. Stages 3 and 4 need separate approval. Consolidates the analysis-host decision of [ADR 0106](./0106-refactoring-operations-by-provider-capability.md) with investigation D-5 of P4-020
- Date: 2026-12-22
- Builds on: [0099](./0099-semantic-fact-model-and-provider-tiers.md) (semantic facts), [0103](./0103-logical-project-model.md) and [0104](./0104-project-model-evaluation-host.md) (project model and evaluation), [0105](./0105-workspace-refactoring-transactions.md) (refactoring transactions), [0106](./0106-refactoring-operations-by-provider-capability.md) (refactoring operations), [0064](./0064-unsafe-rust-exception-policy.md) and [0102](./0102-agent-process-containment.md) (process rules)

:::info Stages 1 and 2 are built
The Roslyn language server can be turned on as an experiment, with one read-only Sorite extension for the LINQ Inspector. No other new executable, process boundary or analysis host is implemented without separate owner approval. Change Signature and Safe Delete stay unavailable until then, rather than approximated with text.
:::

## Question

Sorite's C# intelligence comes from csharp-ls through LSP. Several planned features need compiler facts that LSP has no request for. Should Sorite extend csharp-ls, run one shared Roslyn host, add on-demand helpers, or stay LSP-only? The goal is one design for all of them, not a helper per feature.

## What needs compiler facts

| Capability | Package | What LSP gives today | What it needs |
|---|---|---|---|
| Change Signature, Safe Delete | P4-014 | Nothing (no tested server offers them) | Symbol references with call-site argument binding; a whole-solution edit |
| LINQ Inspector (static) | P4-020 | Hover types only | Operation trees: operator chain, element types, `IEnumerable` versus `IQueryable`, deferred versus materialising |
| Async analysis | P4-020, P4-026 | Analyzer diagnostics, if enabled | Operation trees and data flow (awaits, sync-over-async, fire-and-forget) |
| Dependency injection | P4-020 | Nothing | Registration calls bound to symbols, lifetimes, the consumer graph |
| ASP.NET endpoints | P4-020 | Nothing | Attribute and minimal-API route binding, request and response types |
| EF Core model | P4-020, P4-029 | Nothing | Entity types, configuration calls, navigations, migrations |
| Serialization | P4-020 | Nothing | Attributes, naming policies, required members, bound to symbols |
| Generated code | P4-012, P4-015 | Source-generator output only as files the server reports | Generator-produced documents and their origin |

All of these share one need: compiler-backed questions over the **same** loaded solution. If that state lives in several processes, the design breaks requirement 2 (no duplicate solution loading, compilation state, indexes or caches).

## Requirements (owner, 2026-12-22)

1. The P4-002 semantic fact model stays the language-independent consumer interface.
2. Solution loading, compilation state, semantic indexes and persistent caches are not duplicated.
3. The Rust core stays authoritative for permissions, document revisions, project context, transactions and resources.
4. Every proposed edit goes through the reviewed refactoring transaction engine (ADR 0105).
5. Unsaved documents, multiple target frameworks, project configurations, cancellation and incremental compilation are handled.
6. Instant interaction, progressive intelligence, lazy activation and resource reclamation are kept.
7. The whole process tree is measured (memory, CPU, startup, first semantic result, warm queries, incremental updates, idle) against csharp-ls.
8. Licensing, runtime distribution, toolchain compatibility, maintenance, process isolation and workspace execution risk are assessed.
9. Compiler-backed facts, approximate information and observed runtime behaviour stay distinct.
10. A late or unrelated server edit can never be attributed to a newer refactoring; host-side approval and stale-revision checks stay.
11. Unsupported operations stay unavailable instead of being approximated with text.

## Options

```mermaid
flowchart LR
  core[Rust core: facts, revisions, context, transactions] -- LSP + Sorite requests --> host
  subgraph A[Option A or B]
    host[csharp-ls, stock or extended]
  end
  subgraph C[Option C]
    rls[Roslyn language server + Sorite extension assembly]
  end
  core -. instead of A/B .-> rls
```

**A. LSP-only (baseline).** csharp-ls as today. It covers rename, extract, inline, code actions, hierarchies, diagnostics and navigation (P4-011 to P4-014). It cannot answer anything in the table above beyond hover types. Cost: measured below. It stays the comparison point and the fallback.

**B. Extend csharp-ls.** Add Sorite requests (for example `sorite/operationTree`) to csharp-ls, upstream or in a fork. It keeps one solution load. But csharp-ls is a small community project written in F# (MIT). 0.29 and later need the .NET 11 SDK to run, which already forced users on .NET 10 to keep 0.28 (WSL report, 2026-12-10). The extension surface would be ours to maintain, in F#, against its release pace. This is viable only if upstream agrees to a stable extension point.

**C. One shared Roslyn host.** Use Microsoft's Roslyn language server (`roslyn-language-server`, the server behind the C# extension for VS Code; MIT, a .NET tool on .NET 10, 5.13 prerelease as of 2026-10-15). It loads extension assemblies by path into their own load contexts and composes them with MEF (`ExtensionAssemblyPaths`). A Sorite extension assembly would add the Sorite requests to the same process, workspace and compilation that serve standard LSP. This means one solution load, one Roslyn version for both, and Razor support for free. Costs: it replaces csharp-ls for a folder when selected; its releases are prerelease-labelled; it needs a client notification to open a solution or project (`--autoLoadProjects` exists); and the extension API is internal, so it can break between versions (the provider would pin versions as P4-014 pins commands).

**C′. Own Roslyn host.** A Sorite-written .NET process on `MSBuildWorkspace` that serves LSP and the Sorite requests. Full control, but it rebuilds what B and C already have (completion, diagnostics, formatting and so on). This is the most maintenance of any option, and it is rejected unless C proves unworkable.

**D. On-demand helper.** A separate process started only for one heavy operation. It would have to load the solution again, or receive a snapshot it cannot keep consistent with unsaved buffers. That breaks requirement 2, so it is rejected as the primary design. It stays acceptable only for work that needs no solution state, as `ilspycmd` decompilation already is.

## Proposed direction

**C, staged behind measurement, with A kept as the default until C proves itself.**

- **Facts, not views.** The Sorite extension answers requests with P4-002 facts: kind, symbol, location, evidence and origin. Compiler-backed facts are `Evaluated` and exact. Anything inferred by name is labelled approximate. Runtime observations (P4-026 expression trees, EF Core SQL capture) arrive by a different path and keep their own class (requirement 9). Inspectors render facts and never call the host directly (requirement 1).
- **Edits come back as data.** Change Signature, Safe Delete and any host-computed change come back in the **response** to the request that asked for them, as a workspace edit carrying the document versions it was computed against. They never arrive as `workspace/applyEdit`. The core binds each answer to its request tag, server key and generation, and checks revisions and approvals through ADR 0105. An answer for an older request, a restarted server or a changed document is dropped. That is the P4-014 rule, made stricter (requirements 4 and 10).
- **The core stays authoritative.** The Rust core sends the selected project context (target framework, configuration) as a Sorite notification. Until the host confirms it applied the selection, results are labelled and context-dependent operations are refused, as in P4-013. Trust, per-root permissions, the supervised process, the resource policy (lazy start on the first C# file, idle shutdown, P4H-010 memory-pressure unloading) and cancellation (`$/cancelRequest`, generation drop) stay where they are (requirements 3, 5 and 6).
- **Unsaved text and incrementality** come from the same `didOpen`/`didChange` stream the server already receives. The workspace snapshot answering a Sorite request is the one the editor sees, and Roslyn reuses compilations across edits. Multiple target frameworks: Roslyn loads one project per framework, and requests carry the selected framework, or the first one with a label until a selection is applied. Configuration changes reload the project, as MSBuild global properties require.
- **Unsupported stays unavailable.** Each new operation is offered only when the running host advertises its Sorite capability (P4-014 tables). Nothing falls back to text (requirement 11).

## Measurements

The baseline was measured through the product: core, supervisor and LSP client, exactly as the editor uses csharp-ls. Command: `cargo test -p ide-core --features testing --test dotnet_baseline -- --ignored`. The corpus solution is Newtonsoft.Json (`dotnet-medium`): 4 projects, 951 C# files, the library targeting 8 frameworks, restored beforehand. Development VM: Linux x86_64, 4 vCPU, .NET SDK 10.0.405, csharp-ls 0.28.0. Two runs, 2026-12-22. Advisory.

| Measure | Run 1 | Run 2 |
|---|---|---|
| Server running after opening a file | 638 ms | 655 ms |
| First hover answered (solution loaded) | 6.05 s | 6.01 s |
| CPU spent by the tree until then | 5.6 s | 5.4 s |
| Warm hover, p50 and p95 (21 requests) | 1 ms and 2 ms | 1 ms and 2 ms |
| Edit to new diagnostic | 891 ms | 781 ms |
| CPU in the 30 s after that edit | 3.9 % of one core | 3.6 % |
| Processes in the server's tree | 1 (MSBuild runs in-process) | 1 |
| Tree memory, RSS and PSS | 465 and 422 MiB | 463 and 420 MiB |

The same harness measures every candidate. The figures for C need the unmodified Roslyn language server installed and a provider entry that starts it. That is stage 1, whose figures are [below](#stage-1-measurements). No figures for B or C′ are claimed.

## Assessment

| Concern | A (baseline) | B (extend csharp-ls) | C (Roslyn server + extension) |
|---|---|---|---|
| Solution loaded once | Yes | Yes | Yes |
| Facts beyond LSP | No | Yes, our F# code | Yes, our C# code on Roslyn APIs |
| Licence | MIT | MIT (fork or upstream) | MIT (Roslyn); Sorite is AGPL, so it is compatible |
| Runtime | .NET 11 SDK for 0.29 and later | Same | .NET 10 runtime |
| Distribution | `dotnet tool` (guided today) | Same, or our fork | `dotnet tool` from nuget.org (catalogue entry, checksum pinned, opt-in download as for other managed tools) |
| Maintenance | None | High (fork) unless upstream agrees | Medium: an extension against internal APIs, pinned versions |
| Workspace execution | MSBuild evaluation of project files, trusted folders only | Same | Same; nothing new runs from the workspace |
| Isolation | Supervised child, Sorite resource policy | Same | Same |

## Stages (each needs owner approval)

1. **Measure C unmodified** (done, [results](#stage-1-results)). Add a provider entry that can start `roslyn-language-server` instead of csharp-ls (setting, off by default), and run the baseline harness and the P4-011 to P4-014 real-server tests against it. No Sorite code runs inside it.
2. **Prototype the extension** with one read-only capability (operation-tree facts for the LINQ Inspector), measured for added memory and latency (done, [results](#stage-2-results)).
3. **Edits:** Change Signature and Safe Delete as response-carried edits through ADR 0105, with the late-answer tests of requirement 10.
4. **Decide the default** between csharp-ls and C on the measurements.

## Stage 1 results {#stage-1-results}

Approved by the owner on 2026-12-23 and carried out on the same day: the unmodified server is available as an experiment, off by default, and was measured against csharp-ls. Nothing from stages 2 to 4 was built in this stage. No Sorite code ran in the server (`--extension` is never passed), and csharp-ls stays the default.

### What was added

- **Provider:** `sorite.csharp/roslyn` in `extensions/languages/dotnet/src/roslyn.rs`, behind a switch under **Experiments**. Installation is guided, never automatic. The mechanism is described in [Languages](../architecture/languages.md#experimental-language-servers).
- **One server at a time:** turning the switch stops the old server, and the new one starts only after the old process has ended. Tested with a server that ignores shutdown (`crates/ide-core/tests/experimental_server.rs`).
- **A project-loading step:** the server loads nothing until told what to open. A document opened before that gets a throwaway project in the temporary folder, with its own `dotnet restore`, and answers empty hovers. Sorite therefore names the solution and holds documents and requests until the server says it has loaded.
- **Safer launch:** telemetry is off (the server's default is `all`), and so are automatic restore, single-file projects and source downloads.

### Measurements {#stage-1-measurements}

Measured through the product with `crates/ide-core/tests/dotnet_baseline.rs` (core, supervisor and LSP client, release build), three runs for each server and solution, one at a time with nothing else running. Linux x86_64 virtual machine, 4 vCPU, 16 GB, .NET SDK 10.0.405, csharp-ls 0.28.0, roslyn-language-server 5.13.0-1.26514.10. Medians, with the range of the runs where it matters. Advisory.

- **Small:** MediatR, 160 C# files. Its `net11.0` targets and its benchmark project were removed in a private copy, because the installed SDK does not support them.
- **Medium:** Newtonsoft.Json, 951 C# files, the library targeting 8 frameworks.

| Measure | Small: csharp-ls | Small: Roslyn | Medium: csharp-ls | Medium: Roslyn |
|---|---|---|---|---|
| Server reported running | 0.9 s | 5.6 s (solution loaded) | 0.9 s | 6.1 s (solution loaded) |
| First hover answered | 8.0 s (7.7 to 10.2) | 7.5 s (7.3 to 7.9) | 11.3 s (10.7 to 11.6) | 12.4 s (11.7 to 12.4) |
| CPU until then | 9.2 s | 13.0 s | 15.4 s | 25.4 s |
| Memory after loading, RSS | 275 MiB | 353 MiB | 408 MiB | 731 MiB (704 to 827) |
| Memory after loading, PSS | 268 MiB | 311 MiB | 401 MiB | 688 MiB |
| Memory after searches and edits, RSS | 425 MiB | 539 MiB | 1,630 MiB | 1,945 MiB |
| Peak memory, RSS | 456 MiB | 676 MiB | 1,632 MiB | 1,945 MiB |
| Processes: steady, peak | 1, 2 to 5 | 2, 4 | 1, 2 | 2, 4 |
| Warm hover, p50 | 2.4 ms | 4.2 ms | 1.8 ms | 4.9 ms |
| Warm completion, p50 and p95 | 34 and 70 ms | 13 and 114 ms | 26 and 32 ms | 19 and 55 ms |
| First search for references | 1.5 s | 1.3 s | 28.9 s (27 to 35) | 51.5 s (50 to 59) |
| Warm references, p50 | 17 ms (72 results) | 509 ms (72) | 2.5 s (2,290 results) | 4.0 s (2,290) |
| Edit to new diagnostic, p50 | 0.24 s | 0.54 s | 0.24 s | 0.56 s |
| CPU, first 15 s after editing | 29 % of one core | 74 % | 27 % | 72 % |
| CPU, idle after that | 0.4 % | 0.7 % | 0.3 % | 0.5 % |
| All processes gone after the last C# file closes | 30.0 s | 31.2 s | 30.2 s | 30.9 s |
| First hover after reopening | 8.9 s | 7.1 s | 10.9 s | 11.5 s |

What the figures say:

- **Memory:** the Roslyn server needs about 30 % more on the small solution and 80 % more on the medium one after loading. After a whole-solution search the difference on the medium one is about 20 %, because both servers then keep every project compiled.
- **Start:** the first hover takes about as long with either server. The Roslyn server spends 40 to 65 % more CPU to get there.
- **Queries:** hover and completion are fast enough on both. A reference search is never under half a second with the Roslyn server.
- **Reclamation:** both servers release everything. 30 s of the figure is Sorite's own idle period.
- **Workstation garbage collection** (`DOTNET_gcServer=0`, two runs per solution; a separate check confirmed that the server honours it) did not lower memory clearly: 351 to 354 MiB and 790 to 805 MiB after loading. It is not used.
- **The csharp-ls figures are higher than the 2026-12-22 baseline above** (first hover 11.3 s against 6.0 s). The machine is a different one and the hovered symbol may differ, so compare the two servers within this table only.

**A limit that affects both servers.** The first search for a widely used type on the medium solution takes longer than Sorite's 10 s request timeout, so it fails and has to be repeated. The table gives the whole wait, with 3 or 4 searches for csharp-ls and 5 or 6 for the Roslyn server. Asked directly and left to finish, one search took 36 s with csharp-ls and 28 s with the Roslyn server, so the Roslyn server loses more work when a search is cancelled. This was already so before stage 1 and is not changed here. *Since 2026-12-28 searches have no deadline and are not repeated ([P4H-009](../roadmap/phase-4h-validation.md#p4h-009-searches)).*

### Capabilities {#stage-1-capabilities}

The same real-server tests run against both servers (`dotnet_real`, `refactoring_real`; opt-in). They cover diagnostics, hover, completion, definitions, references across three projects, call and type hierarchies, go to test, workspace symbols, rename across three projects, extract method and inline variable. Both servers pass.

| | csharp-ls 0.28.0 | Roslyn server 5.13 |
|---|---|---|
| Diagnostics | Pushed; compiler rules | Pulled; compiler and IDE rules |
| Extract Variable, Extract Constant, Introduce Parameter | Extract Variable works | Offered behind a client-side menu command; Sorite lists the forms and proposes the chosen one (since P4-035) |
| Fix all occurrences | Not offered | Offered behind a client-side command; Sorite asks for the scope (since P4-035) |
| Organize Imports | Not offered | Not offered |
| Change Signature, Safe Delete | Not usable (dialog; not offered) | Not offered |
| Update references when a file moves | Not offered | Advertised by the protocol but answered with nothing |
| Folder with several solutions | Left to the server | Sorite opens every project instead of guessing a solution |
| References, warm | Milliseconds on a small solution | Never under about 500 ms, because the server collects results in half-second batches |

The client-side menu commands carry the inner actions as data, and `codeAction/resolve` answers each with an ordinary edit (checked for introduce local and introduce parameter with its call sites). Supporting them was client work in Sorite and needed no extension in the server; P4-035 did it for the tested server's shapes ([languages](../architecture/languages.md)).

### Project context {#stage-1-context}

Can the server answer for the framework and configuration the person selected? Tried on a project that targets `net10.0` and `netstandard2.0`, with code under `#if` for each.

| State | Target framework | Configuration |
|---|---|---|
| Selected | Known to Sorite | Known to Sorite |
| Requested | Per request: `_vs_projectContext` in the document identifier | At launch: the `Configuration` environment variable, so a change needs a restart |
| Applied | Yes: each context returned the symbols of its own `#if` branch | Yes: symbols of the `Release` branch appeared |
| Verified | Yes: `textDocument/_vs_getProjectContexts` lists the loaded contexts of a file and its default | Not directly; the server has no request that reports it |

- csharp-ls has no equivalent, so its selections stay labelled as not followed.
- The two requests are Visual Studio extensions of the protocol. They answered without the client claiming to be Visual Studio, but they are not a documented public contract, so their use must be pinned to tested versions.
- Setting `TargetFramework` in the environment also narrows the server to one framework, but it applies to every project of the solution and can break those that do not target it.
- **Used since P4-037** (2026-12-25) for the Roslyn server: requests about a file name the context of the selected framework, and a selected configuration starts the server with `Configuration` set. The framework is reported as *verified* when the server lists it for an open file, the configuration as *applied* ([build selection](../architecture/languages.md#build-selection)). A project with one framework is labelled the same way, `App (net10.0)`.
- With nothing selected, the default context is the framework that loaded first; it differed between starts of the same project.
- A list request that names the file as `textDocument` instead of `_vs_textDocument` ends the server process, so the names are never guessed.

### Limits of this evidence {#stage-1-limits}

- Measured on one Linux x86_64 virtual machine. Windows and macOS were not measured, and the tests with the Roslyn server were not run there.
- The server is a prerelease package. Its version moves with Roslyn's development, and the project-loading notifications are not part of the LSP standard.
- Razor files, projects of the old non-SDK format and solutions of more than 1,000 files were not tried.
- The server watches files with its own in-process watcher, because Sorite does not offer client-side watching. Changes to project files while it runs were not tested.

## Stage 2 results {#stage-2-results}

Approved by the owner on 2026-12-23 as a bounded experiment. csharp-ls stays the default, the Roslyn server stays off by default, and nothing here changes code.

### What was added {#stage-2-added}

- **One extension assembly**, `Sorite.Roslyn.dll` (`extensions/languages/dotnet/roslyn`), loaded into the Roslyn server that already serves the solution. It has two handlers: one that states its versions, and one that reads the LINQ queries of a document from the compiler's operation trees. There is no second process, workspace or index.
- **The [LINQ Inspector](../guides/linq-inspector.md)**, which shows approximate facts from syntax first and then the compiler's.
- **Query facts** in the shared fact model, and the rules for loading, refusing and dropping answers ([Languages](../architecture/languages.md#server-extensions)).
- **A differential harness** for any language (`crates/ide-core/tests/tests_support/differential.rs`), with C# as its first user.

The server's extension requests (`server/_vs_activateExtension` and the `_vs_dispatchExtensionMessage` pair) and the handler interfaces are marked experimental by Roslyn. The extension therefore accepts exactly one server build. The server does not report its version, so the extension's first answer does.

### How correctness was judged {#stage-2-correctness}

Expected results were written by hand from the C# specification and the documentation of the standard operators, before any provider ran. They are comments in a fixture solution (`extensions/languages/dotnet/tests/fixtures/intelligence`): overloads, generics, extension methods, partial types, records, aliases, shadowing, conditional code for two target frameworks, Unicode, code that does not compile, `IQueryable`, `IAsyncEnumerable`, PLINQ, custom operators, and types that only look like LINQ.

- Each provider ran alone on a fresh copy, first with the saved text and then with the same unsaved edits.
- Places are compared as UTF-8 byte offsets. A value counts as equivalent only through a named rule with a reason.
- A disagreement with no written expectation is recorded as unresolved. Providers never outvote each other: both C# servers use the same compiler, so their agreement proves little.
- The .NET compiler confirms the expected errors, and `roslyn/behaviour` confirms the operator table by calling all 270 operators of `System.Linq` and checking what each one reads and when.

| Capability (expected facts: saved, edited) | Sorite, from syntax | csharp-ls 0.28.0 | Roslyn 5.13 | Roslyn with the extension |
|---|---|---|---|---|
| LINQ facts (103, 106) | 84 right without types, 18 missing, 1 wrong, 8 false (saved text) | Unsupported | Unsupported | All right |
| Definitions (14, 14) | Unsupported | All right | All right | All right |
| References of 9 symbols (20, 20) | Unsupported | All right | All right | All right |
| Compiler errors (4, 5) | Unsupported | All right | All right | All right |
| Declarations (37, 38) | 32 right, 5 missing, 1 false (saved text) | 31 right, 1 defect, 7 accepted differences | 33 right, 1 defect, 4 accepted differences | As Roslyn |

**Defects found:**

| Where | Defect | State |
|---|---|---|
| Sorite | A query inside another query's lambda was said to run there, which is wrong when a provider translates it | Fixed: not established |
| Sorite | `Take(3).ToList()` was not read as a query | Fixed |
| Sorite | C# events were listed as properties | Fixed: fields |
| Sorite's extension | For a file of several target frameworks it answered for the server's default, which follows load order: two of three runs on Newtonsoft.Json answered for a framework without `System.Linq` | Fixed: the newest framework, unless one is selected |
| Sorite's operator table | `TryGetNonEnumeratedCount` was said to run the query | Fixed: not established |
| csharp-ls | Events are missing from the outline | Recorded |
| Roslyn | Constructors are listed as methods in the outline | Recorded |

**Known limits of the syntax reading**, checked in every test run: it reads inactive `#if` branches, takes calls of the same names on other types for LINQ, and stops at operators it does not know. While a file has syntax errors, the editor's incremental syntax tree can also differ from a fresh one around the error. Once the error is gone the two are equal again (tested with a fixed sequence of edits).

### Cost of the extension {#stage-2-cost}

Measured like stage 1 (`csharp_query_measurements`, release build, same machine, solutions and server versions): three runs without and three with the extension, one at a time. Medians. Advisory. The files hold 14 queries (Newtonsoft.Json, `ReflectionUtils.cs`) and 56 (MediatR, `ServiceRegistrar.cs`).

| Speed | Small (MediatR) | Medium (Newtonsoft.Json) |
|---|---|---|
| Approximate answer, no server needed: p50, p95, p99 | 16, 19 and 32 ms | 14, 18 and 25 ms |
| First compiler answer, which loads the extension | 0.8 s (0.6 to 1.0) | 0.3 s (0.3 to 0.6) |
| Later compiler answers: p50, p95, p99 | 16, 34 and 92 ms | 10, 16 and 51 ms |
| Compiler answer after an edit: p50, p95 | 156 and 227 ms | 97 and 159 ms |
| Sorite stops waiting for an answer that an edit made useless | Under 0.1 ms | Under 0.1 ms |

| Cost compared with the same server without it | Small | Medium |
|---|---|---|
| Memory before the first question (PSS) | None: it is not loaded | None |
| Memory after the first answer | +11 MiB | +7 MiB |
| Memory after 100 answers | +36 MiB | +36 MiB |
| Memory after 21 edits, each followed by a question | +105 MiB | +106 MiB |
| CPU of the first answer | 3.1 s | 3.2 s |
| CPU of an answer without and with an edit before it | 0.04 and 0.34 s | 0.03 and 0.23 s |

- **Someone who never opens the LINQ Inspector pays nothing.** The extension is loaded by the first question.
- **The memory is mostly the compiler's**, not the extension's: a question makes the server compile the file's project, which hover does not always do. Runs differ by about 50 MiB, so treat these as sizes, not exact figures.
- **The real cost is the server itself**, as [stage 1](#stage-1-measurements) measured: 30 to 80 % more memory after loading than csharp-ls.
- A dropped question was not seen to cost the server extra work: 21 of them used less CPU than the run without the extension, which only shows that the difference is below the noise.

Closing and reopening the project was not measured again: the extension lives and ends with the server process.

### Platforms {#stage-2-platforms}

CI run [51322690450](https://github.com/rowan-smith/Sorite/actions/runs/51322690450), job `C# providers`, one run on each GitHub runner. The runners differ in speed, so compare the providers within a column only.

| Check | Linux x86_64 | macOS arm64 | Windows x86_64 |
|---|---|---|---|
| Operator table against .NET (270 operators) | Pass | Pass | Pass |
| Four-way comparison | Pass | Pass | Pass |
| Solution workflow and symbol search with the Roslyn server | Pass | Pass | Pass |
| Rename and refactorings with the Roslyn server | Pass | Not confirmed | Pass (run [51330803451](https://github.com/rowan-smith/Sorite/actions/runs/51330803451)) |

| Newtonsoft.Json, p50 and p95 | Linux | macOS | Windows |
|---|---|---|---|
| Approximate LINQ answer | 9 and 16 ms | 12 and 22 ms | 11 and 18 ms |
| First compiler LINQ answer | 0.5 s | 0.8 s | 0.5 s |
| Later compiler LINQ answers | 8 and 16 ms | 13 and 20 ms | 11 and 18 ms |
| Compiler LINQ answer after an edit | 111 and 141 ms | 86 and 126 ms | 116 and 172 ms |
| First hover: csharp-ls, Roslyn | 11.2 and 12.6 s | 9.3 and 15.8 s | 13.6 and 14.0 s |
| Edit to new diagnostic, p50: csharp-ls, Roslyn | 0.25 and 0.78 s | 0.32 and 0.75 s | 0.28 and 0.82 s |
| Memory after loading, RSS: csharp-ls, Roslyn | 382 and 777 MiB | Not measured | Not measured |

The measurement reads memory and processor time from `/proc`, so it has them on Linux only.

**Not confirmed on macOS:** the rename changed the right three files, but the test compared their real paths with the temporary folder's linked path and stopped there. The corrected test passes on Windows, and on Linux with a linked temporary folder. GitHub had no macOS runner for the second run.

**Explained on 2026-12-26** ([count](../roadmap/phase-4-validation.md#p4-042-csharp-ls)): it answers for one target framework there. On Windows, csharp-ls returned 182 references to `ReflectionUtils` in both runs. On Linux and macOS it returned 191, as the Roslyn server did on all three. The missing nine are in code that only older frameworks compile. The four-way comparison, whose references are written by hand, found no difference on Windows.

### Native promotion candidates {#stage-2-promotion}

Stages of the [promotion process](../architecture/adaptive-hybrid-intelligence.md#capability-promotion). None changes routing now.

| Capability, C# | Stage reached | Evidence and what is missing |
|---|---|---|
| Declarations of active code (types, methods, constructors, properties, fields, enum members) | Comparative verification; the candidate for the next stage | All right in the fixture. Missing: record parameters, indexers, operators, aliases, `#if` evaluation, and a larger corpus |
| Folding and enclosing ranges in code without syntax errors | Comparative verification | Incremental equals fresh. No server comparison yet |
| LINQ from names | Supplementary, always labelled approximate | Must not be promoted: names cannot tell LINQ from other methods, and types are unknown |
| Definitions, references, diagnostics | Not started | Need binding, which stays with the compiler |

### Recommendation {#stage-2-recommendation}

**Keep the Roslyn server optional, with the extension as an experiment, and keep csharp-ls the default.** The extension is worth its small added cost to someone who already runs the Roslyn server. LINQ facts alone do not justify the cost of the server for everyone.

| Way of hosting | Finding |
|---|---|
| **Roslyn server with an extension (this stage)** | Works. One solution load, exact facts, small added cost. The interfaces are experimental, so each server update needs a check |
| **Extension of csharp-ls** | Its [documentation](https://github.com/razzmatazz/csharp-language-server) and options describe no way to add requests. It can run the Roslyn analyzers a project refers to, but those only report diagnostics. So this needs a change accepted by its project, or a fork. Not started: it needs approval, and an upstream proposal would come first |
| **Own Roslyn host** | Would load the solution a second time or replace the server's whole feature set. Not justified by these results |
| **Lighter settings of the same server** | Workstation garbage collection gave no clear saving in stage 1. `DOTNET_GCConserveMemory=5` (two runs per solution) gave none either: every figure stayed inside the range of the ordinary runs or above it |
| **Without the tool's launcher process** | It holds about 18 MiB (PSS) beside the server. Starting the server directly would save that but depends on the package's folder layout. Not adopted |

Before stage 3 is decided, two things are worth settling: whether Roslyn's extension interfaces stay stable over a few releases, and whether csharp-ls would accept an extension point.

### Limits of this evidence {#stage-2-limits}

The owner accepted stage 2 with these limits on record.

- csharp-ls returned 182 references on Windows where every other run returned 191. It answered for .NET 10 only and left out code that only older frameworks compile ([platforms](#stage-2-platforms)).
- The corrected rename and refactoring test has not run on macOS. It has to pass there before the final Phase 4 acceptance.
- The fixture is small and written for this purpose. It shows that the facts are right for the constructs it holds, not for all C#.
- **Version compatibility:** the extension answers for one server build only. Each server update needs the extension rebuilt and the comparison run again.
- **Provisioning:** the extension is not in Sorite's builds. It has to be built from source and copied by hand, and Sorite installs neither it nor the server.
- Razor files were not tried. Visual Basic queries are not read.
- Solutions larger than Newtonsoft.Json (951 files, 8 frameworks) were not measured.

## Provisioning plan for the extension {#provisioning}

**Proposed 2026-12-25 (P4-037), not built.** Today the extension is built from source and copied by hand. The plan keeps it experimental and opt-in, with csharp-ls as the default. It does not start stage 3.

**Recommendation: build the extension with Sorite's own builds and put it beside the application.** It then takes effect only for someone who has turned on the Roslyn server and opens the LINQ Inspector.

| Way to provide it | Finding |
|---|---|
| **Beside the application** (recommended) | One file of 34 KiB, from Sorite's own source, at the same version as Sorite. The core already looks there. No download and no new trust |
| Built on the person's computer | Needs a matching .NET SDK and fetches packages, for a file that would be the same |
| Downloaded separately | Needs a place to publish it, a hash and an update path, for 34 KiB |

**Build.** Release and development builds run `dotnet build` once and copy the same file into every package, since it holds no machine code. It holds none of Roslyn's code either: Roslyn is only compiled against. Two builds in different folders gave the same bytes once the source path was mapped (`PathMap`), so the build can record a hash that anyone can check.

**Check.** The `C# providers` job must build the file that ships, then run the four-way comparison, the operator table and the workflow tests with it. A build without a passing comparison carries no extension.

**Offer.** Settings show one line under the Roslyn server: whether the extension is present, for which server versions, and the installed version. Sorite does not install the server; it shows the command with the tested version. A copy in the settings folder wins over the one beside the application, so a person's own build still works, and the line says which is used.

**A server version that was not tested:**

1. The extension states the server's version in its first answer. That check stays, and an unlisted version gives no compiler facts.
2. The inspector keeps the approximate list and names both versions, as today. The settings line says the same after the first use. Before that the version is "not known yet", because the server does not report it earlier.
3. There is no "use it anyway". A wrong fact shown as the compiler's is worse than an approximate one.
4. A new server version is added to `EXTENSION_SERVERS` only after the comparison passes with it on Linux, Windows and macOS. The list can hold several versions while one build works with all of them.

**Needs the owner's approval:** shipping a .NET assembly in Sorite's packages. The licence is Sorite's own.

**Order of work once approved:** the build step and hash; the comparison against the shipped file; packages and their contents test; the settings line; the guide, which loses its manual steps.

## Consequences

- One .NET process per solution keeps the memory budget near today's figure. [Stage 1](#stage-1-measurements) states the actual difference.
- csharp-ls stays supported. Users who prefer it keep everything delivered in P4-011 to P4-015, and the new capabilities are unavailable there, with the reason given.
- Version pinning of the Roslyn server becomes part of the provider (as for refactor commands in P4-014). A server update that breaks the extension disables its capabilities; it does not corrupt anything.

## Alternatives considered

Options B, C′ and D above. Writing Sorite-side analyses over syntax only was rejected under requirement 11.

## Amendment 2026-12-23: verified hybrid intelligence

Owner-directed pipeline addition: [verified hybrid intelligence](../architecture/adaptive-hybrid-intelligence.md#verified-hybrid-intelligence-differential-verification-and-capability-promotion) governs Stage 2. Reconcile the Stage 1 experimental branch into the working branch (not main), preserving this amendment and concurrent changes. Retain csharp-ls default, Roslyn experimental/explicit opt-in. One read-only LINQ assembly in selected Roslyn, same workspace/snapshots, pinned contract, revision/context/generation checks, bounded output and cancellation. No extra production host/index, query execution or mutations. Compare native, csharp-ls, stock and extended Roslyn for overlapping capabilities; independent reviewed operation-tree fixtures for LINQ, unsupported marked honestly. Native syntax candidates remain approximate. Record incremental and whole-tree performance, larger/multi-target and cross-platform limits, discrepancy/coverage evidence. Shared operation-specific reference deadlines, client code-action menu and project-context findings carried to relevant remaining packages/P4H-009/010. Razor unverified. Investigate csharp-ls alternatives only as justified; no fork/new host without approval. Return for Stage 2 review; no Stage 3/default change. Planning amendment only, not evidence of merge or implementation.
