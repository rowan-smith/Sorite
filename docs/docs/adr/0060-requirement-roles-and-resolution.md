# 0060: Requirement roles and pure resolution

- Status: Accepted by the owner on 2026-12-10 at the Phase 3 013E checkpoint.
- Date: 2026-12-09
- Builds on [0059](./0059-shared-toolchain-discovery.md); Phase 3 task 013B

## Context

013A lists what is installed. Projects state what they need in their own files: `global.json`, `.nvmrc`, `rust-toolchain.toml`, `requires-python`, and others. IDE-side tools need things too. A C# language server may need .NET 10, while the project it serves targets .NET 8 and must keep building with its own SDK. Each provider used to read some of these files itself, and none explained its choice.

## Decision

- **Two roles.** A *project* requirement is what builds, runs, tests and debugs the user's code. A *service* requirement is what an IDE-side tool needs to run. They are resolved independently. A service's installation reaches only that service's process: its folder goes first on `PATH`, together with the variables its probe declares (`DOTNET_ROOT = "{bin}"`, `JAVA_HOME = "{root}"`). Project tasks and the project environment never get them.
- **Generic constraints, ecosystem readers.** `ide-toolchains` has the operators: exact, prefix, ranges of comparisons, channel, .NET-style roll-forward with a band size, and *unresolved*. It knows no file format. Ecosystem readers (in `ide-languages` until 013D moves them) turn each file into these operators statically. They never evaluate MSBuild, Gradle, CMake or scripts. Anything that would need evaluation is *unresolved* and explained, never guessed.
- **Files state versions, never paths.** `global.json` `sdk.paths` and `rust-toolchain.toml` `path` are refused. A compiler path in `CMakePresets.json` keeps only its name. Only an installation that discovery listed can be chosen.
- **Resolution is a pure function** of the requirement, the installed snapshot and the user's choice. It runs nothing and always produces an explanation. Order: an override, then the user's saved choice, then the best fitting installation. A mismatch with an override or a choice is reported as a problem, not overruled. If two installations fit equally, nothing is picked silently.
- **One requirement decides per tool.** Dedicated version files decide before shared ones (`.tool-versions`, `mise.toml`), which decide before manifest ranges (`engines`, `requires-python`, target frameworks). The others are checked against the choice, and a disagreement is a problem.
- **Choices are user state.** A per-project, per-tool choice is saved in the user's configuration folder, never in the workspace.

## Consequences

- One query (`Ide::project_toolchains`, `Ide::resolve_service`) answers what each project and service gets, and why. Providers move onto it in 013D.
- Node `lts/*` aliases stay unresolved until release data exists (the 013C catalogue).
- Ecosystem rules change between releases. The roll-forward policies follow the .NET `global.json` documentation as checked on 2026-12-09.

## Alternatives considered

- **Running the tools to resolve** (`dotnet --list-sdks`, `nvm which`). This would match the tools exactly, but it spawns processes and depends on each tool's own lookup, which may differ from what Sorite discovered.
- **Per-ecosystem resolver code in the shared crate.** This would be more precise, but every ecosystem's rules would live in the shared crate, against ADR 0042.

## Validation

`ide-toolchains` requirement tests (documented roll-forward cases, prefixes, ranges, overrides, selections, ambiguity, channels, architecture, and seeded property tests). `ide-languages` reader tests: one row per recognised file, plus malformed, oversized, deeply nested and conflicting inputs, and the nested `.nvmrc` monorepo. `ide-core` `project_requirements`: a .NET 8 project beside a .NET 10 service, saved choices, and edits picked up. `src-tauri` `toolchains`: the bridge.

## Amendment 2026-12-23: discovery-first optional tools and language-version fallback

Refine origin preference only after explicit override/choice, project requirement/roll-forward, trust, ABI and provider compatibility (including tested server/extension pins) are satisfied: reuse compatible developer-installed tools before otherwise equivalent managed copies or new downloads. Keep project versus service runtime separation and pure resolution, explain conflicts/ambiguity, no silent override or workspace execution. Apply to optional collectors/converters and language services through existing registry; see [toolchains](../architecture/toolchains.md#amendment-2026-12-23-discovery-first-optional-tools-and-language-version-fallback).
