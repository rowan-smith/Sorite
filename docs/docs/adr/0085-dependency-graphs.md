# 0085: Dependency graphs with labelled facts, resolved only on request

- Status: Proposed (2026-12-14), implemented in Phase 3 028, for the owner's review at the next checkpoint.
- Date: 2026-12-14
- Builds on [0051](./0051-contribution-registries.md) (contribution registries), [0052](./0052-core-invalidation-events.md) (invalidations), [0053](./0053-caller-identity-and-access-classes.md) (access classes) and [0054](./0054-subsystem-ownership.md) (subsystems); design: [Dependency graphs](../architecture/dependencies.md)

## Context

Phase 3 028 asks for one dependency graph across Cargo, NuGet, pip, uv, Maven, Gradle, npm, pnpm, Yarn, Conan and vcpkg: direct and transitive packages, requested and resolved versions, duplicates, cycles, and navigation between manifests and lockfiles. It must reuse existing parsers, take the real graph from each ecosystem's tool only when authorised, never fake a resolution, keep static and resolved facts apart, run nothing automatically, and stay bounded and lazy. The core must not learn any ecosystem.

## Decision

1. **A dependencies role in the language contract** (contract 3.5, additive). A provider names its files (`dependency_files`), reads their text into a graph without I/O (`read_dependencies`), says which command resolves the real graph (`resolve_dependencies`, with an optional output file in a host folder and a sentence on what it needs), and reads that command's output (`read_resolved`). A language opts in with the `dependencies` key in its manifest. Every provider is compiled in and first-party; providers from extensions wait for an approved runtime (P4-036).
2. **Facts are labelled.** Every graph is `Declared` (manifests), `Locked` (lockfiles) or `Resolved` (the tool). A broken lockfile falls back to declared with a note. Requirements that cannot be found are listed as `missing` with a reason, and edges whose path a lockfile does not record are marked `indirect`, never invented.
3. **One shared graph model with bounds.** Packages (`name`, version, origin: member, registry, path, git), edges (requested constraint, kind, location), missing requirements and notes. A builder enforces 50,000 packages, 500,000 edges and 10,000 missing entries and marks a graph past them truncated. Files: 64 per project, 32 MiB each.
4. **A dependencies subsystem** owns projects, read graphs and resolutions, and marks `Invalidation::Dependencies` (vocabulary 1.10). Graphs are read on a worker the first time they are asked for, and again when the watcher reports a change to one of their files. Edits mark them stale until saved. Shared analysis (depth, duplicates, cycles, paths) runs on any graph.
5. **Resolving runs only when asked, only in trusted folders.** The command runs supervised: 300 seconds, cancellable, output bounded, secrets kept out of the environment, any output file in a host folder. A resolved graph whose files change is marked stale and is never resolved again on its own. A tool's failure is shown with its reason.
6. **Locations, not ranges, from providers.** Providers say where a package is written as a key path (JSON, TOML, YAML) or a byte range (XML, line formats). The core turns these into editor ranges with its own format readers, which gives navigation between manifests and lockfiles in both directions without ecosystem code.
7. **Package details are stated, not looked up.** A package carries the description, licence, homepage, repository, documentation link and file location that its files or the tool state. The host checks the location exists. An archive inside the open folders is inspected by the artifact inspectors; a folder is handed to the frontend; an archive outside the open folders is refused with the reason.
8. **Commands with handlers and access classes:** `dependencies.refresh`, `dependencies.resolve` (trusted), `dependencies.cancel` and `dependencies.goToCounterpart`. The view `dependencies` is registered on the right side.

## Consequences

- Opening a folder runs nothing and fetches nothing; reading a graph needs no trust.
- Scripts are not run to read them: Gradle build scripts and `conanfile.py` are read as text, so computed dependencies appear only after resolving, and the graph says so.
- Some static graphs hold constraints only (vcpkg has no lockfile). Some resolutions report state rather than a fresh solve: `dotnet list package` needs a restore first, and Python resolution reports the selected environment.
- Each ecosystem adds a provider in its language module; the core and the view stay the same.
- Package management, version browsing and vulnerability information (029) build on this graph.

## Open question for the owner

Artifact inspection reads only inside the open folders, so a dependency's JAR in `~/.m2` or a NuGet package in `~/.nuget/packages` cannot be inspected from the graph. Allowing read-only inspection of known package-cache folders would make "inspect this dependency" work everywhere; it widens what Sorite reads without the user opening the folder. Not done without the owner's decision.
