---
title: Dependency graphs
---

# Dependency graphs

Sorite shows each project's dependencies as one graph: the packages, the edges between them, the version each requirement asks for and the version that was chosen. The same graph serves every ecosystem: Cargo, NuGet, pip, uv, Poetry, Maven, Gradle, npm, pnpm, Yarn, Conan and vcpkg. Phase 3 028 built it; the design is proposed as [ADR 0085](../adr/0085-dependency-graphs.md).

You can:

- see direct and transitive dependencies, with the requested constraint, the resolved version, the kind (normal, dev, build, optional, peer) and where each package comes from;
- find duplicate versions of a package, dependency cycles, and every path that brings a package in;
- jump from a requirement in a manifest to its entry in the lockfile and back;
- see a package's licence, description, homepage, repository and docs links, and open its sources or archive;
- ask the ecosystem's own tool for the real graph, when you trust the folder.

## Three kinds of facts

Every graph says which kind of facts it holds, and the view labels it.

| Facts | Comes from | Runs anything? |
|---|---|---|
| **Declared** | The manifests only (`Cargo.toml`, `package.json`, `pom.xml`, `vcpkg.json`...). Versions are constraints, not choices. | No |
| **Locked** | The lockfile (`Cargo.lock`, `package-lock.json`, `uv.lock`, `packages.lock.json`, `gradle.lockfile`, `conan.lock`...). | No |
| **Resolved** | The ecosystem's tool (`cargo metadata`, `npm ls`, `mvn dependency:tree`, `conan graph info`...). | Yes, when you ask |

Reading declared and locked graphs is pure: the provider gets the files' text and returns a graph. Nothing runs, nothing is fetched, and no trust is needed. A broken lockfile falls back to the declared graph, with a note saying why.

:::info Nothing runs on open
Opening a folder lists the projects but reads no graph. A graph is read the first time a view or command asks for it, on a worker thread. Resolving runs the ecosystem's tool only when you ask, only in a trusted folder, and never again on its own.
:::

## How it fits together

```mermaid
flowchart LR
    W[File watcher] -->|manifest or lockfile changed| S
    V[Dependencies view / commands] -->|request| S[Dependencies subsystem]
    S -->|file texts| P[Language provider]
    P -->|declared or locked graph| S
    S -->|trusted, on request| T[Ecosystem tool<br/>supervised]
    T -->|output| P
    P -->|resolved graph| S
    S -->|Invalidation::Dependencies| V
```

- **Contract** (`ide_language_api::dependencies`, contract 3.5): the graph types, a builder that keeps the bounds, and four provider methods. `dependency_files` names the manifests and lockfiles; `read_dependencies` reads them; `resolve_dependencies` says which command to run; `read_resolved` reads its output.
- **Providers**: one per language module, chosen by the language's `dependencies` key in `extension.toml`. The core has no ecosystem knowledge.
- **Subsystem** (`ide-core/src/dependencies.rs`): owns projects, graphs and resolutions, reports `Invalidation::Dependencies` (vocabulary 1.10), and turns every place a package is written into a document range with the host's own JSON, TOML, YAML and XML readers.

## Resolving

A resolution runs the provider's command under supervision, like a task: trusted folders only, 300 seconds at most, cancellable, output bounded to 64 MiB, secrets kept out of the environment. When a tool writes its graph to a file, it writes into a temporary folder of the host, never into the project. A real test for each ecosystem checks that resolving changed no file in the project.

When a manifest or lockfile changes, the resolved graph is marked **stale** and kept. It is not resolved again until you ask.

| Ecosystem | Static graph | Resolved by |
|---|---|---|
| Cargo | `Cargo.toml`, `Cargo.lock` | `cargo metadata --locked` |
| npm, pnpm, Yarn 1 and Berry | `package.json`, workspaces, each lockfile | `npm ls`, `pnpm list`, `yarn list` or `yarn info` |
| uv, Poetry, pip | `pyproject.toml`, `requirements*.txt`, `uv.lock`, `poetry.lock` | the selected interpreter's installed packages (`importlib.metadata`) |
| NuGet | `.csproj`, `Directory.Packages.props`, `packages.lock.json` | `dotnet list package --include-transitive --no-restore` (after a restore) |
| Maven | `pom.xml` with parents, properties and `dependencyManagement` | `mvn dependency:tree` (JSON) |
| Gradle | build scripts as text, the version catalog, `gradle.lockfile` | `gradle dependencies` for every included project |
| Conan | `conanfile.txt`, `conanfile.py` as text, `conan.lock` | `conan graph info --format=json` |
| vcpkg | `vcpkg.json` | `vcpkg depend-info --format=json` |

:::note What a static read cannot see
Gradle scripts and `conanfile.py` are code. Sorite reads them as text and never runs them, so a dependency a script computes is seen only when you resolve; the graph says so in a note. Lockfiles that list packages without edges (`conan.lock`, Gradle's lockfiles) attach the packages you did not declare to the project as **indirect** edges, whose path is unknown.
:::

## Analysis and navigation

The same analysis runs on any graph:

- **depth** from the project's own packages;
- **duplicates**: one name at several versions;
- **cycles**, up to 64 of 64 packages each;
- **paths** that bring a package in, up to 16.

Each package and requirement keeps where it is written: a key path in a JSON, TOML or YAML file, or a byte range in XML and line formats. The subsystem turns these into editor ranges, so `dependencies.goToCounterpart` jumps from a requirement to its lockfile entry and back. `Ide::dependency_versions` offers the versions already locked or resolved, as a completion hook for manifests.

## Package details and inspection

A package carries what a file or the tool states about it, never looked up online: description, licence, homepage, repository, documentation link, and where its files are on this machine. `Ide::dependency_package` returns these, with the files only when they exist. `Ide::inspect_dependency` opens them:

- an archive (JAR, wheel, package archive) inside the open folders goes to the [artifact inspectors](./artifact-inspection.md), read-only and bounded;
- a folder (a Cargo source folder, `node_modules/x`, a site-packages folder, a restored NuGet package) is handed to the frontend to show;
- an archive outside the open folders, such as a JAR in `~/.m2`, is refused with the reason, because artifact inspection reads only inside the open folders.

| Ecosystem | Details from | Files |
|---|---|---|
| Cargo | `cargo metadata` | the package's source folder |
| npm | `package-lock.json` (licence) | `node_modules/<name>` |
| pnpm | `pnpm list` | the installed folder |
| Python | the environment's metadata | the installed top-level package |
| NuGet | restore folder | `~/.nuget/packages/<id>/<version>` (or `NUGET_PACKAGES`) |
| Maven | local repository | the JAR in `~/.m2/repository` |
| Conan | `conan graph info` | the package folder, once the binary is in Conan's cache |
| vcpkg | `vcpkg depend-info` (licence, homepage) | not stated |

Yarn and Gradle state neither details nor files.

## Limits

- **Bounds:** 64 files per project, 32 MiB per file, 50,000 packages, 500,000 edges, 10,000 missing requirements. A graph past a bound says it is truncated.
- **Declared-only cases:** vcpkg has no lockfile, so its static graph has constraints only. A NuGet solution where some projects lack `packages.lock.json` shows the declared graph.
- **NuGet** lists packages only after a restore; listing never restores. It passes `--no-restore`, because the .NET 10 SDK restores before listing otherwise, so it needs the .NET 10 SDK or newer.
- **Python** resolution reports the selected environment, which may differ from the lockfile until it is synced.
- **Extensions:** dependency providers from extensions wait for an approved extension runtime (P4-036).
- **Inspection outside the open folders:** archives in package caches are not inspected; whether artifact inspection may read package caches is an open question in ADR 0085.
- **Package operations** (search, add, update, remove, restore, outdated, audits) are on [their own page](./package-operations.md).
- **Frontends:** the Dependencies tool window (right side) and the Dependencies nodes in the project tool window are built by the native workbench. The WebView workbench is not extended.
