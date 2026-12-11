# P4-007 — Logical project model and workspace graph

**Task identifier:** P4-007. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P0.

## Objective

Represent projects, their groups, targets, source sets and relationships as a logical model separate from the folder tree, shared by every consumer.

## Relevant architectural context

Phase 4 spec 4. Multi-root ownership exists (ADR 0030); providers discover projects statically for tasks. There is no shared notion of solution, project reference, source set, test root or generated source.

## Dependencies and prerequisites

P4-002, P4-004. Uses Phase 3 028 dependency graph.

## Existing implementation to inspect or reuse

ide-core roots.rs and project ownership; provider project discovery in ide-languages; Phase 3 018 run configurations; 028 dependency discovery.

## Functional requirements

- Model: workspace, root, project group (solution, Cargo workspace, Gradle build, package workspace), project, target, build configuration, source set (main, test, generated, resources), external library, and edges (project reference, dependency, shared or linked source).
- Several solutions and nested projects in one root; a file may belong to more than one project and the active context is explicit.
- Project membership and exclusions; project-specific settings layered over workspace and user settings.
- A workspace dependency graph query combining project references and package dependencies.
- Change events with generations when project metadata changes.

## Architectural and integration requirements

- The model is filled by provider contributions (P4-008, P4-009) through one contract; the core holds no ecosystem rules.
- Static facts and evaluated facts are distinguished; evaluated facts need execution permission and record how they were obtained.
- The model is exposed to the frontend independently of the filesystem view, for the Phase 5 explorer.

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

- No explorer UI (Phase 5 004).
- No evaluated build models here.

## Required automated and manual tests

- Synthetic provider with nested, overlapping and cyclic structures.
- Generation and stale-query tests.
- Large graph bounds.

## Measurable acceptance criteria

- Every existing consumer of project ownership (LSP routing, tasks, debug, VCS, search scope, AI) reads the shared model.
- A file in two projects shows both and routes by the explicit active context.

## Required documentation and ADR updates

- Proposed ADR: logical project model.
- architecture/components.md and a new architecture/projects.md.

## Known risks and limitations

- Ecosystems disagree about what a project is; the model stays minimal and provider-specific detail is carried as typed metadata.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: architecture, rust-engineering, unit-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-007 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(007): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: the focused project view of the project tool window (U7).** The logical model replaces the interim provider-based source of UI-007 without changing the view: logical projects, modules, packages, dependencies and sources by default, All Files as the toggle.

## Amendment 2026-12-11: appearance and icon packs

Requested by the owner on 2026-12-11; ADR 0065 accepted with conditions the same day (/docs/docs/adr/0065-appearance-packs-and-semantic-icons.md). Specification /docs/docs/architecture/appearance-packs.md; order of work /docs/docs/roadmap/appearance-packs.md#4-order-of-work-in-the-queues. Publish classification keys through the NF-R11 contract for what the model knows: source sets (`folder-role.source`, `.test`, `.generated`, `.resources`), file membership (`role.test`, `role.generated`), project groups and projects (`project.group.*`, `project.*`, `build-system.*`). Data only; no new scanning.
