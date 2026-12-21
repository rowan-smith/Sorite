# 0103: Logical project model and workspace graph

- Status: Accepted (owner, 2026-12-20, at the P4-010 checkpoint; proposed P4-007, 2026-12-19)
- Date: 2026-12-19
- Builds on: [0030](./0030-multi-root-workspaces.md) (multi-root ownership), [0052](./0052-core-invalidation-events.md) (invalidations), [0054](./0054-subsystem-ownership.md) (subsystems), [0065](./0065-appearance-packs-and-semantic-icons.md) (classification keys), [0099](./0099-semantic-fact-model-and-provider-tiers.md) (fact authority)

## Context

Before Phase 4 every feature that needed "the project of this file" read the raw discovery report and applied its own rule: language-server routing took the deepest project root of the file's language, debugging the deepest root containing the program, tasks the deepest root containing the active file, tests and coverage looked projects up by id. None of them knew about solutions or Cargo workspaces, test or generated folders, shared sources, or a file that belongs to two projects. Phase 4 navigation, refactoring, inspections, impact analysis and the Phase 5 project explorer all need one answer.

## Decision

1. **One model, filled only by providers.** Each `ProjectDescriptor` a project provider discovers carries `ProjectFacts` (provider contract 3.17): an optional group (kind, name, defining file), source sets by role (main, test, generated, resources), exclusions, references to other projects, build configurations, per-variant facts (one per target framework or build variant), unresolved notes, namespaced metadata, and the facts' origin. The core holds no ecosystem rule: a solution, a Cargo workspace and a Gradle build are all "a group of kind X".
2. **Static and evaluated facts are distinct.** `FactOrigin` is `Static` (read as written), `Partial` (read as written, but conditions or computed values are listed as unresolved) or `Evaluated` (from a supervised evaluation the person allowed, recording the tool, its version and the command). Evaluated facts need the workspace execution permission and are never produced by opening a folder (P4-008, P4-009 deliver the evaluators).
3. **A subsystem owns the model** (`ide-core` `project_model`). It is rebuilt on the owner thread from the discovery report only when discovery finishes, restarts or a toolchain choice changes: bounded bookkeeping, no file access, no polling. The model is an immutable snapshot behind an `Arc`.
4. **Membership and the active context.** A file belongs to every project with a source set containing it, minus projects that exclude it; a project without source sets owns its root except the folders of projects nested in it. Lookups walk the file's folders once (cost proportional to path depth, not to the number of projects). When a file is in several projects the **active context** decides which one routes its work: the person's explicit choice for that file while it is still valid (at most 1,024 kept, oldest dropped), else the deepest match, ties by discovery order.
5. **Edges.** Project references resolve against discovered projects by root folder or project file; a reference that matches none is kept as unresolved, never guessed. Explicit source sets that overlap become shared-source edges. Cycles are allowed and reported; closures visit each project once.
6. **Generations.** A rebuild that changes content advances the generation and marks `Invalidation::Projects` (invalidation vocabulary 1.22). Rediscovery that finds the same content keeps the generation. While discovery re-runs after a manifest change the previous model is kept for routing and labelled **stale**. A query made against an older generation gets `Stale` instead of a mixed answer.
7. **Consumers read the model.** Language-server routing, task selection for the active file, debug defaults, test and coverage runs, run configurations, profiling, the AI project graph and the "Project" search scope go through `Ide::project`, `project_context_for`, `projects_of` and `project_search_scope`. The workspace dependency graph combines model references with the package graphs already read (Phase 3 028) and lists projects whose packages were not read rather than assuming none.
8. **Project settings layer.** A project may override the model-owned keys `project.configuration` and `project.variant` (validated against what the project declares) over workspace and user values. Other settings have no project layer yet.
9. **Bounds.** 4,096 projects and 65,536 edges per model; per project 512 source sets, 256 exclusions, 256 references, 32 configurations and metadata entries of at most 256 bytes, 256 variants (source sets, exclusions and variants raised in P4-008 and P4-009 for multi-project solutions and multi-module builds). Relative paths are dropped and `..` is applied lexically. Every trim is a note on the model and the model says when it is truncated.

## Consequences

- One place answers "which project", so P4-011 onward and the Phase 5 explorer build on it rather than on the folder tree.
- Providers that give no facts keep working: their projects get the root-as-main default, which reproduces the old "deepest root" routing.
- The model is as good as the providers' facts. Evaluated facts arrive per ecosystem in P4-008 and P4-009; until then most facts are static.
- Project-layer settings cover only the model's own keys; editor and language settings per project are future work.

## Alternatives considered

- **Keep each consumer's rule.** Rejected: rules already disagreed (language-filtered versus any project), and none handled overlap.
- **Projects as folders in the file tree.** Rejected: ecosystems disagree with folders (linked sources, several projects per folder, test roots elsewhere).
- **A query engine or database for the model.** Rejected for now: the model is small and rebuilt rarely; an `Arc` snapshot with two hash maps answers every query in this package. Revisit with the large-workspace measurements carried to P4H-009.
