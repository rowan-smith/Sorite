# 0108: .NET intelligence architecture

- Status: Proposed (2026-12-22, for owner review; consolidates the analysis-host decision of [ADR 0106](./0106-refactoring-operations-by-provider-capability.md) with investigation D-5 of P4-020)
- Date: 2026-12-22
- Builds on: [0099](./0099-semantic-fact-model-and-provider-tiers.md) (semantic facts), [0103](./0103-logical-project-model.md) and [0104](./0104-project-model-evaluation-host.md) (project model and evaluation), [0105](./0105-workspace-refactoring-transactions.md) (refactoring transactions), [0106](./0106-refactoring-operations-by-provider-capability.md) (refactoring operations), [0064](./0064-unsafe-rust-exception-policy.md) and [0102](./0102-agent-process-containment.md) (process rules)

:::info Proposal only
Nothing here is built. No new executable, process boundary or analysis host is implemented without separate owner approval. Change Signature and Safe Delete stay unavailable until then, rather than approximated with text.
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

The same harness measures every candidate. The figures for C need the unmodified Roslyn language server installed and a provider entry that starts it. That is stage 1 below, which needs owner approval because it adds a second C# server to the provider. No figures for B, C or C′ are claimed yet.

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

1. **Measure C unmodified.** Add a provider entry that can start `roslyn-language-server` instead of csharp-ls (setting, off by default), and run the baseline harness and the P4-011 to P4-014 real-server tests against it. No Sorite code runs inside it.
2. **Prototype the extension** with one read-only capability (operation-tree facts for the LINQ Inspector), measured for added memory and latency.
3. **Edits:** Change Signature and Safe Delete as response-carried edits through ADR 0105, with the late-answer tests of requirement 10.
4. **Decide the default** between csharp-ls and C on the measurements.

## Consequences

- One .NET process per solution keeps the memory budget near today's figure. Stage 1 states the actual difference.
- csharp-ls stays supported. Users who prefer it keep everything delivered in P4-011 to P4-015, and the new capabilities are unavailable there, with the reason given.
- Version pinning of the Roslyn server becomes part of the provider (as for refactor commands in P4-014). A server update that breaks the extension disables its capabilities; it does not corrupt anything.

## Alternatives considered

Options B, C′ and D above. Writing Sorite-side analyses over syntax only was rejected under requirement 11.

## Amendment 2026-12-23: verified hybrid intelligence

Owner-directed pipeline addition: [verified hybrid intelligence](../architecture/adaptive-hybrid-intelligence.md#verified-hybrid-intelligence-differential-verification-and-capability-promotion) governs Stage 2. Reconcile the Stage 1 experimental branch into the working branch (not main), preserving this amendment and concurrent changes. Retain csharp-ls default, Roslyn experimental/explicit opt-in. One read-only LINQ assembly in selected Roslyn, same workspace/snapshots, pinned contract, revision/context/generation checks, bounded output and cancellation. No extra production host/index, query execution or mutations. Compare native, csharp-ls, stock and extended Roslyn for overlapping capabilities; independent reviewed operation-tree fixtures for LINQ, unsupported marked honestly. Native syntax candidates remain approximate. Record incremental and whole-tree performance, larger/multi-target and cross-platform limits, discrepancy/coverage evidence. Shared operation-specific reference deadlines, client code-action menu and project-context findings carried to relevant remaining packages/P4H-009/010. Razor unverified. Investigate csharp-ls alternatives only as justified; no fork/new host without approval. Return for Stage 2 review; no Stage 3/default change. Planning amendment only, not evidence of merge or implementation.
