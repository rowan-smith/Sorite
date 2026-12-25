# 0109: Framework module contract

- Status: Accepted (owner, 2026-12-23, at the P4-022 checkpoint, subject to the recorded capability limitations); proposed in P4-020
- Date: 2026-12-22
- Builds on: [0099](./0099-semantic-fact-model-and-provider-tiers.md) (semantic fact model), [0107](./0107-cross-language-relations-from-provider-anchors.md) (cross-language relations), [0108](./0108-dotnet-intelligence-architecture.md) (.NET intelligence, proposed)

## Context

P4-020 to P4-022 add framework intelligence (routes, dependency injection, configuration, entities, components) for .NET, Java, JavaScript, Python, Rust and C++. The phase requires it to be modular and capability-driven, "never a second IDE inside the IDE": no framework-specific code in the shared core or shell, detection from project facts, lazy loading, labelled convention-based facts, and supported versions stated.

Compiler-backed facts for .NET wait for the host proposed in ADR 0108. The contract must work with syntax-only facts now and accept compiler facts later without changing consumers.

## Decision

1. **Framework modules come from language providers.** `LanguageProvider::framework_modules()` returns modules implementing `ide_language_api::frameworks::FrameworkModule` (provider contract 3.20). The core lists them from every registered provider; it holds no framework knowledge of its own.
2. **A module declares a spec**: a stable id, a shown name, the framework versions it was checked against, the fact kinds it reports, and the files it reads (extensions and exact names). The host reads only those files, and only for detected modules.
3. **Detection from the project file and the project model.** `detect` receives each project file's text (bounded, 256 KiB) with its target frameworks and the project's facts, and answers with a version and evidence in words, or nothing. A module may ask to be kept only when it finds facts (`needs_facts`: a web SDK implies Razor support but does not prove its use).
4. **Facts per file, pure.** `facts` reads one file (bounded, 1 MiB; at most 2,048 facts, 512-byte texts) and reports facts of a fixed set of kinds (endpoint, service, configuration binding, launch profile, entity, data context, migration, component), each with a position, a detail, a basis and an optional link: a place in the same file, a type name or a member name. Modules never see other files, never run anything and never touch the network.
5. **The host resolves links.** It collects declarations from the same files with the existing declaration queries, and resolves type and member links by name, preferring candidates in the fact's own unit (the folder of its project file) and, for bare member names, the same file. Ambiguous links list every candidate (at most 20); unresolved links say why. Links are never guessed.
6. **Findings per unit.** `inspect` receives the module's facts of one unit at a time, so separately built projects of a solution do not conflict.
7. **Basis is part of every fact.** `Basis::Convention` (read from syntax by the framework's conventions) or `Basis::Compiler` (resolved by the compiler). Every view shows it. Facts from the ADR 0108 host, when approved, arrive with `Compiler` through the same contract; consumers do not change.
8. **Lazy and bounded.** Nothing runs until the person asks (Show Frameworks). One scan at a time on a worker thread, cancellable, bounded at 20,000 files, 10,000 facts and 200,000 link declarations; a scan that stops early says so. The report lives in the core's semantic state and marks the Search invalidation; the native view is generic over fact kinds.

```mermaid
flowchart LR
  P[Language provider] -->|framework_modules| H[Core framework host]
  H -->|project file text| D[detect]
  H -->|each file it reads| F[facts]
  H -->|declarations| L[link resolution]
  F --> L --> I[inspect per unit] --> R[Report]
  R --> V[Frameworks view]
```

## Consequences

- A new framework is a module in its language extension plus fixtures; the core and the view need no change.
- Syntax-only facts miss what code computes at run time (routes from variables, registrations in helper methods) and may link ambiguously; the basis label and the ambiguous list keep that visible.
- **Added in P4-035 (contract 3.35).** `FrameworkModule::run` describes how a fact is run: a module by name, a launch profile, or a task the project already has. It carries no command, so running stays with the providers and the permissions that already govern it. The person saves and starts the configuration. `LanguageProvider::launch_profile` reads a profile's values for Run and Debug alike. `framework.<id>` keys come from detection after project discovery. Configuration keys are relations and completion ([ADR 0107](./0107-cross-language-relations-from-provider-anchors.md)).
- Code roles (`role.controller` and the like) stay rules on names in the language manifests. A role read from a framework's facts would need the whole project scanned in the background.

## Alternatives considered

- **Framework logic in the core** (one ASP.NET Core analyser next to the search code). Rejected: the phase forbids framework-specific core code, and every language would grow the core.
- **Inferring frameworks from file contents alone** (a `using Microsoft.AspNetCore` anywhere). Rejected: detection must come from project facts; contents decide only the facts.
- **Running the framework's own tools** (for example `dotnet ef migrations list`, or the app's route table at run time). Rejected for this package: it builds and runs workspace code, which needs execution permission, and is observed runtime behaviour, not static facts. It may come later as a separately labelled, consented source.
- **Waiting for the ADR 0108 host.** Rejected: the owner allowed framework work that needs only static facts to proceed, provided convention-based facts are labelled.

## Addendum (P4-021, 2026-12-22)

Java and JavaScript modules needed four additions, all within provider contract 3.20 (nothing outside the framework modules uses these types yet):

- `FrameworkSpec::project_files`: the build files a module reads when a target's package is a folder (`pom.xml`, `build.gradle.kts`, `build.gradle`, `package.json`). .NET modules keep reading the target's own project file.
- `FactKind::Injection`: an injection point (a constructor parameter, an injected field, an `inject(…)` call), linked to the injected type. Which implementation the container injects is not decided.
- `FactLink::Symbol { name }`: a declaration of any kind by name, preferring types and callables (a React component constant, an Express handler function).
- `FactLink::File { path }`: a file of the project, relative to its root (a `.vue` component, a template, a package entry point). The host refuses `..` components and absolute paths.

The host now detects per package and records each module's units (package folders); a module reads only its units' files, so modules of one ecosystem do not read each other's packages. Every package of a workspace that detects a module adds a unit, and the first stated version is shown.


## Addendum (P4-022, 2026-12-22)

Python and Rust modules, and measurement on real repositories (Flask, the FastAPI full-stack template, Axum), led to three changes, still within provider contract 3.21:

- `FrameworkFact::group`: which application or router a fact belongs to, when the module can tell (the file, the functions around the declaration and the receiver). `inspect` compares only facts of the same group. Tests and examples build many applications in one package; grouping project-wide reported 129 handlers answering `GET /` in Flask's own repository. Modules that leave it `None` keep the previous behaviour (one application per unit). A clash between objects that are joined elsewhere (a blueprint mounted without a prefix) is then not found; that is preferred to findings nobody can act on.
- **A module applies to its own provider's projects.** A request for a project uses only the modules of the provider that discovered it, so a folder that is both a Python and a JavaScript project lists Node.js once, in the JavaScript project.
- **Same-file preference for `Symbol` links.** Among candidates of the fact's own unit, a declaration in the fact's own file wins (each Axum example declares its own `handler`). Several declarations in that file stay ambiguous.

A package folder is a unit only if it is the project root or holds a build file some module reads, so Python import packages belong to their distribution rather than forming units of their own.

## Addendum: consuming compiler-backed facts (owner acceptance, 2026-12-23)

The owner accepted this ADR on condition that future compiler-backed facts can be consumed without duplicating semantic indexes or repeating syntax scans unnecessarily, and that analysis stays lazy, bounded and language-independent. These rules bind the first compiler-backed source (ADR 0108, stage 2 or later) and any later one:

1. **One report, one store.** Compiler facts are `FrameworkFact`s with `Basis::Compiler`, delivered for one unit and framework, and stored in the same `FrameworkReport` in the core's semantic state. No second fact store, and no framework-specific index beside the symbol index (P4-006) and the language server's own.
2. **A covered pair is not read by convention.** When a compiler source covers a (unit, framework) pair, the convention reader for that pair is not run, rather than run and its facts discarded. Convention facts stay for pairs no compiler source covers, labelled as now. A unit never holds both a convention fact and a compiler fact for the same declaration.
3. **No syntax pass for compiler facts.** A compiler source's facts arrive from the server with their places. The core does not parse files again to place or link them.
4. **Links resolve once.** Today a convention scan reads the declarations of the files it lists, bounded at 200,000, to resolve symbol links within the scan. When compiler facts arrive, their links resolve through the server's symbol answers or the symbol index, not through a further declarations pass. Moving convention links onto the symbol index, once its completeness can be told per unit, is the next step, so the two never diverge.
5. **Same laziness and bounds.** A compiler source is asked only when the person asks (Show Frameworks or an action that needs the fact), is cancellable, answers within the report's fact and finding bounds, and carries the generation of the project context it was computed for. An answer from an older generation is dropped, as other semantic answers are.
6. **Language-independent consumers.** Views, links and inspections read `FactKind`, `Basis` and places only. A new source adds no consumer code.
