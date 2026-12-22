# P4-020 — Framework intelligence contract and .NET frameworks

**Task identifier:** P4-020. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P1.

## Objective

Define how framework-aware intelligence plugs in, and deliver it for representative .NET frameworks.

## Relevant architectural context

Phase 4 spec 8; owner requirement on ASP.NET Core, Razor and Blazor. Framework knowledge must be modular and capability-driven, never a second IDE inside the IDE.

## Dependencies and prerequisites

P4-008, P4-011, P4-016.

## Existing implementation to inspect or reuse

.NET provider; project model; cross-language relations (P4-015); Razor language tooling options and their licences.

## Functional requirements

- A framework module contract: detection from project facts, contributed relations (route to handler, service registration to implementation, configuration key to binding, entity to table), inspections, navigation and completion sources, each with supported versions.
- ASP.NET Core: routes, controllers and minimal API endpoints, dependency-injection registrations, configuration binding, launch profiles.
- Razor and Blazor: evaluate available language tooling for redistribution and capability; integrate if permitted, otherwise document the gap.
- Entity Framework Core: entity and context relationships and migrations listing, read-only.

## Architectural and integration requirements

- Framework modules are loaded lazily when their framework is detected.
- Facts come from the compiler-backed provider or analysis host where possible; convention-based facts are labelled.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No designer tooling.
- No claims from syntax highlighting alone.

## Required automated and manual tests

- Real ASP.NET Core, Blazor and EF Core fixtures on the supported SDK range.

## Measurable acceptance criteria

- Route-to-handler and registration-to-implementation navigation works on the fixtures with evidence in the matrices, including supported framework versions.

## Required documentation and ADR updates

- Proposed ADR: framework module contract.
- Compatibility matrices: framework rows for .NET.

## Known risks and limitations

- Razor tooling licensing and embedding complexity may force a partial result.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: language-intelligence, integration-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-020 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(020): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: contributions through the language module.** Framework views, node kinds, run-configuration types, inspections and settings pages (under Languages and frameworks, U16) register through the contribution mechanisms; no framework-specific control or label in the shared shell (U15, U18).

## Amendment 2026-12-11: appearance and icon packs

Requested by the owner on 2026-12-11; ADR 0065 accepted with conditions the same day (/docs/docs/adr/0065-appearance-packs-and-semantic-icons.md). Specification /docs/docs/architecture/appearance-packs.md; order of work /docs/docs/roadmap/appearance-packs.md#4-order-of-work-in-the-queues. Framework modules publish `framework.*` keys for projects and code roles (`role.controller`, `role.service`, `role.model`, `role.entity`, `role.migration`, `role.route`, `role.view-template`) for files through the NF-R11 contract, from facts they already compute. Packs never detect frameworks.

## Amendment (2026-12-16): language extensions and inspectors

Source: [Language extensions and engineering inspectors](../../docs/docs/roadmap/language-extensions-inspectors.md) (readiness audit, owner request 2026-12-16).

- The framework module contract decides whether .NET inspectors live in `sorite.csharp` or in framework modules (`sorite.efcore`, `sorite.dotnet-linq`).
- **LINQ Inspector (static):** pipeline of operators with element types between them, query-expression and method-chain forms, `IEnumerable` versus `IQueryable`, deferred versus materialising operators, possible multiple enumeration, premature materialisation, client-evaluation boundaries, navigation between nodes and source. Compiler-backed only; anything textual is labelled approximate. Owner decision D-5 of the plan: a Sorite Roslyn analysis host versus facts through P4-002.
- **LINQ provider and runtime** (expression trees, EF Core `ToQueryString` translation, executed SQL capture, round trips, N+1, plans, timings and allocations): needs P4-026 evaluation and P4-028/029; never an independent LINQ-to-SQL translator; static analysis, runtime expression trees, provider SQL and observed execution are shown as distinct sources; trust and execution permission apply.
- **Dependency Injection Inspector:** registrations, dependency graph, lifetimes, missing registrations, cycles, lifetime incompatibilities (captive dependencies), registration-to-consumer navigation.
- **ORM Inspector (EF Core):** entities, entity-to-table mappings, navigations, tracking behaviour, query composition, migrations; table facts from P4-029 only when connected.
- **Serialization Inspector (.NET):** System.Text.Json and Newtonsoft attributes, naming policies, required and optional members, contract compatibility; previews that run application code need separate approval.
- **API contract (.NET):** endpoint discovery for controllers and minimal APIs, request and response types, links to OpenAPI documents (standalone OpenAPI 3.0 validation already delivered by the plan).

## Amendment (2026-12-16): owner decisions on language extensions and inspectors

Source: [Language extensions and engineering inspectors, section 6a](../../docs/docs/roadmap/language-extensions-inspectors.md#6a-owner-decisions-2026-12-16).

- **D-5 (investigation only):** compare extending or reusing csharp-ls, a shared Roslyn host and a dedicated helper process for compiler-backed facts (LINQ, DI, async, operation trees). The P4-002 semantic fact model stays the language-independent consumer interface. Do not load a solution, compilation state or index twice. Measure total resource use, subprocesses included. Any new executable, process boundary or workspace-code execution needs separate owner approval before implementation.

## Amendment (2026-12-22): .NET intelligence architecture

Owner decision at the P4-015 checkpoint: the analysis-host question of ADR 0106 and D-5 are consolidated into one proposal, [ADR 0108](../../docs/docs/adr/0108-dotnet-intelligence-architecture.md) (proposed; csharp-ls baseline measured with `crates/ide-core/tests/dotnet_baseline.rs`). Compiler-backed .NET inspectors (LINQ, DI, endpoints, EF Core, serialization, async, operation trees) wait for its staged approval; no new executable, process boundary or host is built without it. Framework work that needs only static project facts, LSP results or text-labelled-approximate detection may proceed.
