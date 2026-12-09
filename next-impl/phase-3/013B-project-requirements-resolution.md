# 013B — Project requirement detection and version resolution

**Task identifier:** 013B. **Phase:** Phase 3 (amendment). **Priority:** P0.

## Objective

Work out which tools and versions a project needs, pick a matching installation, and explain the choice, while keeping the runtime an IDE service needs separate from the SDK the project targets.

## Relevant architectural context

013A lists what is installed. Projects state what they need in ecosystem files. A C# language server that needs .NET 10 must not change which SDK a .NET 8 project builds with; the same holds for a Node-hosted server beside the project's Node, and a JDK that runs a Java server beside the project's JDK.

## Dependencies and prerequisites

013A. Blocks 013C, 013D, 014–017.

## Existing implementation to inspect or reuse

ide-languages provider `ToolchainRequest` and discovery inputs (provider/mod.rs); dotnet.rs `global.json` handling; python.rs interpreter selection; ide-core roots and project ownership (roots.rs); schema recognition from 013.

## Functional requirements

- Two requirement roles resolved independently: `project` (what builds, runs, tests and debugs the user's code) and `service` (what an IDE-side tool needs to run).
- Version-file recognition, read statically: `rust-toolchain(.toml)`, `global.json` (version, `rollForward`, `allowPrerelease`, `paths`), `TargetFramework(s)` as declared, `.python-version`, `pyproject.toml` `requires-python`, `.venv` and `conda` markers, `.nvmrc`, `.node-version`, `package.json` `engines` and `packageManager`, `.java-version`, `.sdkmanrc`, Maven toolchains and Gradle toolchain declarations as declared, `.tool-versions`, `mise.toml`, `CMakePresets.json` toolchain hints.
- A constraint model (exact, range, channel, roll-forward policy) with per-ecosystem comparison rules contributed as data plus small pure functions.
- Resolution result: chosen installation, or none with the reason and the nearest candidates; always with a human-readable explanation.
- Project-specific selection persisted per project in user-local state; a workspace file can express a requirement but never a path to execute.
- Compatibility checks between selected tool, architecture and project target, reported as diagnostics.
- Shared installations: two projects with compatible requirements resolve to the same installation.

## Architectural and integration requirements

- Resolution is a pure function of (requirements, installed snapshot, overrides) so it is testable without tools.
- Service runtimes are passed to the service process only, through its own spawn environment; project files, project environment and tasks are untouched.
- Requirements are re-read on watcher events for the recognised files and invalidate by generation.
- Results flow to providers through one query; providers stop reading version files themselves in 013D.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Version files are untrusted: bounded size and depth, no evaluation of MSBuild, Gradle or scripts in this package.
- A requirement can never widen permissions or point to a binary inside the workspace as a trusted tool.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No evaluated build models (Phase 3 017 and Phase 4 008–009 own those).
- No installation.
- No UI beyond diagnostics text.

## Required automated and manual tests

- Table-driven unit tests per version file with valid, malformed, oversized and conflicting inputs.
- Property tests for constraint matching and roll-forward.
- Fixture: .NET 8 project with a server needing .NET 10 resolves two different installations and the project SDK is unchanged.
- Fixture: monorepo with two Node versions and nested `.nvmrc`.
- Regression: existing Rust, .NET and Python fixtures resolve as before.

## Measurable acceptance criteria

- For each recognised file there is a test that shows the parsed constraint and the explanation text.
- The service-versus-project fixture passes on Linux and in the Windows and macOS extended tier.
- No tool is executed during resolution.

## Required documentation and ADR updates

- Proposed ADR: requirement roles and resolution rules.
- docs/docs/architecture/toolchains.md resolution section.
- docs/docs/roadmap/language-compatibility.md: version-file rows per language.

## Known risks and limitations

- Declared target frameworks can be conditional; without MSBuild evaluation the answer is marked unresolved, not guessed.
- Ecosystem rules (for example .NET roll-forward) change between releases; keep rules versioned and cite the official documentation checked.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-3.md. Load only the skills named here: architecture, language-intelligence, unit-testing, property-based-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for 013B to the ledger /docs/docs/roadmap/phase-3-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase3(013B): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
