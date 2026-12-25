# 0107: Cross-language relations from provider anchors

- Status: Accepted (2026-12-22, owner, at the P4-015 checkpoint; proposed P4-015, 2026-12-21)
- Date: 2026-12-21
- Builds on: [0100](./0100-index-store-engine-and-layout.md) (index store), [0101](./0101-indexing-coordinator-and-adaptive-budget.md) (indexing coordinator), [0105](./0105-workspace-refactoring-transactions.md) (refactoring transactions), [0106](./0106-refactoring-operations-by-provider-capability.md) (refactoring operations)

## Context

P4-015 asks for relationships across language boundaries (build references, generated bindings, contracts and their generated code, configuration keys), navigable both ways and included in usages, with automation only for kinds whose precision is measured. Language servers stop at their own language. Inferring such links by matching strings across files is noisy and, presented as fact, misleading (a package exclusion).

## Decision

1. **Providers report anchors, the host joins.** A `RelationProvider` (in `ide_language_api::relations`) reads one file at a time and reports anchors: one end of a relation, with kind, end (source or target), an ecosystem-prefixed key, the written text and position, and evidence in words. The host joins a source and a target with the same kind and key. Providers never see other files, never run anything, and skip what they cannot resolve statically (variables, globs, absolute paths, paths leaving the folder). Ecosystem providers live in the language extensions (`LanguageProvider::relations`); contract providers live in `ide_languages::contracts`.
2. **Anchors are stored per file in the index** (family `sorite.index.relations`), so a change re-reads only that file, and lookups run on a worker over the store plus the unsaved buffer asked about. Build references join only inside one open folder.
3. **Classes.** Build references and generator inputs are exact; contract bindings (names derived from contract declarations inside a file whose generator names the contract) are approximate. A key with more than one target is ambiguous: every target is listed, approximate, nearest folder first. Heuristic providers are excluded from the index (none ship).
4. **Usages.** Find References adds the relations of the name at the caret as a separate cross-language group after the server's results.
5. **Automation is gated by measured precision, per provider.** On the dogfooding corpus every reviewed Cargo, CMake, Maven and MSBuild edge was correct (threshold: no wrong edge among those reviewed; Cargo also confirmed by `cargo metadata`). Only those providers' build references are rewritten, and only inside Move With References, as part of the one reviewed semantic proposal: unambiguous, in files without unsaved changes, text without escapes or entities, with the written text as the expected text so a changed file fails the preflight. Everything else is listed with its reason.
6. **No cross-boundary rename.** Generated code is regenerated, not edited; Sorite does not run generators (workspace execution). Contract bindings are never edited.

## Consequences

- A new relation kind or ecosystem is a provider in its extension plus a corpus measurement; the host needs no change unless the kind is to be automated, which also needs an entry in the measured list.
- The index costs an extra family holding anchors of build files, contracts, generated files and, since P4-035, configuration files and the code that names their keys (other files produce none).
- Small samples (Maven 9 and MSBuild 21 edges) back automation for those providers; every rewrite is still reviewed, and the samples are recorded for re-measurement as the corpus grows.
- Configuration-key bindings are a relation since P4-035 (contract 3.35): C#, Spring and Django. They are never automated and always approximate: the key is exact, but which file wins depends on the environment the program starts in. A reader links to its own project's settings files when they set the key, else to every file that does. Values are never put in an anchor. [Measured](../roadmap/phase-4-validation.md#p4-035-frameworks) on six repositories.
- FFI and P/Invoke declarations and OpenAPI clients are not covered: no provider reports them reliably yet.

## Alternatives considered

- **Text matching across files** (a name in a contract found anywhere in code). Rejected: no evidence of a link, and the package forbids heuristics presented as fact.
- **Running build tools** (`cargo metadata`, `dotnet msbuild -getProperty`, Maven, CMake) for exact graphs. Rejected for relations: it executes workspace configuration and needs the execution permission; the project model (P4-007/008) already does that under consent. The corpus measurement uses `cargo metadata` offline as an oracle only.
- **Providers that read several files.** Rejected: the host keeps bounds, invalidation and caching per file, and providers stay pure.
