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

## The workspace dependency graph

`Ide::workspace_dependency_graph` joins project references from the model with the package dependencies of projects whose dependency graph was read ([dependencies](./dependencies.md)). Projects whose packages were not read are listed as such, never shown as having none.

## Project settings

A project can override `project.configuration` and `project.variant`, validated against what the project declares, over workspace and user values. Other settings have no project layer yet.

## Limits

- Facts are only as complete as the providers make them. Evaluated models (MSBuild, `cargo metadata`, Gradle, CMake) come with P4-008 and P4-009 and always need the execution permission.
- The model is rebuilt whole on each discovery; incremental rebuilding and large-workspace lookup measurements are carried to P4H-009.
- Version control works per repository and does not consult projects.
