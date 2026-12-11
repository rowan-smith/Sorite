# P4-008 — Project model providers: Cargo and .NET

**Task identifier:** P4-008. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P0.

## Objective

Fill the logical project model for Rust and .NET with real workspace structure, including trusted evaluated models where static reading cannot be correct.

## Relevant architectural context

Phase 4 spec 4.1; owner requirement for deep .NET evaluation. Phase 3 017 adds richer Cargo discovery and a trusted MSBuild model; this package completes and generalises them onto P4-007. Static .NET discovery cannot resolve conditions, imports, SDK-computed properties or multi-targeting.

## Dependencies and prerequisites

P4-007; Phase 3 013A–013E, 017.

## Existing implementation to inspect or reuse

ide-languages provider/rust.rs and dotnet.rs; the trusted evaluation delivered in 017; toolchain resolution for `global.json`.

## Functional requirements

- Rust: `cargo metadata` under execution permission (workspaces, members, targets, features, cfg, build scripts and proc-macro crates marked), static fallback marked partial; feature and target selection as project context.
- .NET: `.sln`, `.slnx` and `.slnf`; project references; an out-of-process evaluation host using the project's own SDK for properties, items, conditions, imports, `Directory.Build.*`, central package management and multi-targeting, with one model per target framework; static fallback marked unresolved where conditions apply.
- SDK resolution follows `global.json` through 013B and never alters the project.
- Generated sources and intermediate output directories are identified.
- Design-time evaluation never builds, restores or runs targets beyond evaluation unless the user starts it.

## Architectural and integration requirements

- The evaluation host is a supervised subprocess with a versioned protocol, bounded output and timeouts, started lazily and unloaded when idle.
- Its runtime requirement is a `service` role distinct from the project SDK.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- MSBuild evaluation executes project-controlled logic: it requires the execution permission, is explained in the consent text, and is never triggered by opening a folder.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No Razor or framework intelligence (P4-020).
- No NuGet operations (Phase 3 029).

## Required automated and manual tests

- Fixtures: Cargo workspace with features and build script; .NET multi-targeted solution with conditions, central package management and `Directory.Build.props`; several solutions in one folder.
- Restricted folder: static model only and nothing executed (sentinel target).
- Real SDK matrix in the extended tier.

## Measurable acceptance criteria

- For the multi-targeted fixture each target framework has its own resolved references.
- The sentinel proves no evaluation without permission.
- Model refresh after editing a project file does not restart the IDE or unrelated services.

## Required documentation and ADR updates

- architecture/projects.md.
- Compatibility matrices: Rust and .NET project-system rows.
- Proposed ADR for the .NET evaluation host.

## Known risks and limitations

- The MSBuild API surface and SDK layout change across SDK versions; test the supported range and state it.
- Evaluation can be slow on large solutions; cache per project generation.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: language-intelligence, security, integration-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-008 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(008): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: the focused project view (U7).** Ecosystem-specific node kinds, icons and context actions are contributed by the language module through the model; none is hard-coded in the shared shell. A .NET solution shows its projects and their contents, not the raw folder tree.
