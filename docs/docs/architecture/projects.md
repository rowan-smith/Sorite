---
title: Projects and the workspace graph
---

# Projects and the workspace graph

Sorite keeps a **logical project model** apart from the folder tree: projects, the groups they are built in (a .NET solution, a Cargo workspace, a Gradle build), their source folders by role, and the references between them. Every feature that asks "which project is this file in?" asks this model ([ADR 0103](../adr/0103-logical-project-model.md), P4-007).

## Where the model comes from

```mermaid
flowchart LR
  snap[Workspace snapshot<br/>names, small manifests] --> prov[Project providers<br/>one per ecosystem]
  prov -->|ProjectDescriptor + ProjectFacts| report[Discovery report]
  report --> model[Project model<br/>ide-core subsystem]
  model --> lsp[Language-server routing]
  model --> tasks[Tasks, run configurations]
  model --> debug[Debug, tests, coverage, profiling]
  model --> search[Project search scope]
  model --> ai[AI project graph]
  model --> view[Project view]
```

Discovery runs on a background worker when a frontend first asks for projects. It reads file names and small manifests only, never runs project code and starts no service. Each provider returns `ProjectDescriptor`s carrying **project facts**:

| Fact | Meaning |
|---|---|
| Group | The solution, workspace or build the project belongs to, with its defining file |
| Source sets | Folders by role: main, test, generated, resources. None means "the root is main source" |
| Exclusions | Folders inside the root that are not the project's (vendored trees, build output) |
| References | Other projects it references, by root folder or project file |
| Configurations, variants | Build configurations; per target framework or variant, its own references, packages and defines |
| Origin | `static` (read as written), `partial` (conditions left unresolved and listed) or `evaluated` (a supervised evaluation the person allowed, with tool, version and command) |
| Metadata | Ecosystem detail the shared model has no field for, as `ecosystem.key` |

The core holds no ecosystem rule. It applies bounds (4,096 projects, 65,536 edges, per-project list limits), drops relative paths, applies `..` lexically and notes every trim on the model.

## Which project a file belongs to

A file belongs to every project with a source set containing it, minus projects that exclude it. A project without source sets owns its root except the folders of projects nested inside it. A lookup walks the file's folders once, so its cost grows with path depth, not with the number of projects.

:::info One file, two projects
Shared or linked sources and overlapping layouts put a file in several projects. The model lists all of them. The **active context** decides which one routes the file's work (its language server, the task to run, the debug default): the person's explicit choice for that file while it is still valid, otherwise the closest match.
:::

## Freshness and generations

| State | When |
|---|---|
| Unavailable | No folder open, or discovery not asked for yet |
| Discovering | The first discovery is running |
| Ready | Built from the latest discovery |
| Stale | A manifest changed; the previous model keeps routing until discovery finishes again |

A rebuild that changes the content advances the **generation** and marks `Invalidation::Projects`. Rediscovery with the same result keeps it. A query made against an older generation is answered with "stale, ask again" rather than mixing two models.

Polled project folders also stamp their manifest files, so a manifest edited in place (no folder change) still triggers rediscovery.

## Evaluated models

Some facts only the build tool knows: MSBuild conditions, imports and multi-targeting, Cargo's resolved targets and features. A provider that can ask its tool offers **Evaluate Project Model** ([ADR 0104](../adr/0104-project-model-evaluation-host.md), P4-008).

```mermaid
sequenceDiagram
  participant P as Person
  participant C as Core (project model)
  participant W as Worker thread
  participant V as Provider
  participant T as Build tool (one-shot)
  P->>C: Evaluate (after reading the consent text)
  C->>C: execution permission of the root?
  C->>W: start (at most 2 at once)
  loop at most 64 steps
    W->>V: next step, given outputs so far
    V-->>W: command
    W->>T: supervised run (deadline, output bound)
    T-->>W: output
  end
  W->>V: read every output
  V-->>W: evaluated facts + files read
  W-->>C: result
  C->>C: rebuild the model (new generation)
```

| Ecosystem | What runs | What it never does |
|---|---|---|
| Rust | `cargo metadata --format-version 1 --no-deps --offline`, `rustc --print cfg` | resolve or download dependencies, build, run build scripts |
| .NET | `dotnet msbuild <project> -getProperty:… -getItem:…`, again per target framework of a multi-targeted project; the SDK `global.json` selects | run targets, restore, write files |
| Java (Maven) | `mvn -B -o help:effective-pom`, the wrapper when present | go online, build, write into the project |
| Java (Gradle) | `gradle --offline --no-daemon -q help` with an init script that prints the model; project cache in Sorite's [private temporary folder](./security.md#shared-temporary-folder) | go online, build, keep a daemon, write `.gradle/` into the project |
| JavaScript and TypeScript | the project's own `tsc --showConfig -p <tsconfig>` (with Node), per tsconfig | compile, emit, install |
| Python | the project's environment's interpreter (else `python3`) with `-E -B -c` to print its version and `sys.path` | run a build backend, install, write bytecode |
| C and C++ (CMake) | `cmake [--preset <first>] -S <project> -B <private folder>` with File API queries; the folder is outside the workspace and removed afterwards | build, touch the project's own build folders |
| C and C++ (Meson) | `meson setup <private folder> <project>`, then `meson introspect --targets --buildsystem-files --projectinfo` | build, touch the project's own build folders |

- **Static first.** Without evaluation the model shows static facts. Cargo facts are marked partial. .NET facts are partial when a condition, a property or `Directory.Build.*` is involved, and each case is listed.
- **Permission.** Evaluation needs the root's execution permission, is refused in a restricted folder without asking the provider for anything, stops when trust is withdrawn and never starts on its own.
- **Freshness.** A result lists the files it read. When the watcher reports a change to one of them, the model shows the static facts again with "changed since the evaluation: evaluate again". Results are not kept across restarts.
- **Per framework.** A multi-targeted .NET project has one variant per framework, each with its own project references, packages (central versions applied) and defines. A Cargo package has a variant for its default features and one per feature.

| Ecosystem | Group | Source sets | Generated, excluded |
|---|---|---|---|
| Rust | Cargo workspace (`Cargo.toml` with `[workspace]`) | `src`, `examples` (main); `tests`, `benches` (test), per package | `target/` excluded |
| .NET | Solution (`.sln`, `.slnx`, `.slnf`; several in one folder form one group) | each project's folder (test projects as test) | `obj/` generated, `bin/` excluded (evaluated: the project's own paths) |
| Java | Maven reactor, Gradle build (`settings.gradle[.kts]`) | `src/main/java`, `src/main/resources`, `src/test/java` per module (evaluated: the build's own source sets) | annotation-processor output generated; `target/`, `build/` excluded |
| JavaScript and TypeScript | npm, pnpm or Yarn workspace | each member's `src` (or folder) and test folders; evaluated: `rootDir` | `outDir`, `dist`, `build`, `out`, `node_modules` excluded |
| Python | uv workspace (`[tool.uv.workspace]`) | `src/` or the project folder; `tests`/`test` (test); evaluated: editable roots on `sys.path` | environments, `build`, `dist`, `*.egg-info` excluded |
| C and C++ | CMake or Meson project | each target's listfile folder (tests as test); evaluated: the folders of each target's sources | `build`, `out`, `.cache` excluded; evaluated: generated sources in the build folder |

Evaluated inputs are watched. The folders of the files an evaluation read are added to the watched folders (at most 1,024 inputs over all projects), so an edit to a member's `tsconfig.json` or a subproject's build file marks the result stale even when that folder is not open in the explorer.

Environments are a Python project's variants: each environment found by its files (`.venv`, `venv`, `env`, uv's project environment) is listed with its Python version. The one in use is the project's [toolchain](./toolchains.md#project-toolchain).

## The workspace dependency graph

`Ide::workspace_dependency_graph` joins project references from the model with the package dependencies of projects whose dependency graph was read ([dependencies](./dependencies.md)). Projects whose packages were not read are listed as such, never shown as having none.

## Project settings

A project can override `project.configuration` and `project.variant`, validated against what the project declares, over workspace and user values. Other settings have no project layer yet.

## Limits

- Facts are only as complete as the providers make them. Rust and .NET evaluate (P4-008); Java, JavaScript and TypeScript, Python and C and C++ follow in P4-009.
- .NET: F# and VB projects are not modelled; defines added by targets (such as `NET8_0`) are not in evaluated results; runtime identifiers are not modelled. One evaluation covers at most 64 commands; projects beyond that are listed as not evaluated.
- Rust: host target only; cross-compilation targets are not modelled.
- The model is rebuilt whole on each discovery; incremental rebuilding and large-workspace lookup measurements are carried to P4H-009.
- Version control works per repository and does not consult projects.
