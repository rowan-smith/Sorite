# P4-009 — Project model providers: Java, JavaScript and TypeScript, Python, C and C++

**Task identifier:** P4-009. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P0.

## Objective

Fill the logical project model for the remaining four ecosystems with the same static-first, evaluated-with-consent approach.

## Relevant architectural context

Phase 4 spec 4.1. Phase 3 014–016 deliver first slices for Java, JS/TS and C/C++; Python exists. This package moves them onto the shared model and deepens them.

## Dependencies and prerequisites

P4-007; Phase 3 014, 015, 016, 017.

## Existing implementation to inspect or reuse

The providers delivered by Phase 3 014–017 and their discovery code; dependency discovery from 028.

## Functional requirements

- Java: Maven reactor modules and effective model, Gradle multi-project and included builds through the Gradle Tooling API or an equivalent supervised process under permission; source sets, test roots, annotation-processor output, language level per module.
- JS/TS: npm, pnpm and Yarn workspaces, `tsconfig` project references and path mappings, package exports, generated output directories.
- Python: projects and packages from `pyproject.toml` and conventional layouts, environments as project context, namespace packages, test roots; build backends are not executed without permission.
- C and C++: compilation databases, CMake file API under permission, presets, targets, per-file flags, include and define sets, generated headers; Meson introspection where available.
- Each ecosystem marks static versus evaluated facts.

## Architectural and integration requirements

- Same contract as P4-008; no ecosystem logic in the core.
- Evaluation processes are supervised, lazy and unloaded when idle.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Gradle, CMake configure and Python build backends execute project code and need the execution permission.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No framework intelligence (P4-021, P4-022).

## Required automated and manual tests

- One real multi-module fixture per ecosystem, plus the corpus entries.
- Restricted-folder sentinel per evaluator.
- Changed-metadata refresh tests.

## Measurable acceptance criteria

- Cross-project edges are present for each fixture.
- Nothing is executed in a restricted folder.
- Compatibility matrices updated with evidence links.

## Required documentation and ADR updates

- architecture/projects.md.
- Compatibility matrices for Java, JS/TS, Python, C and C++.

## Known risks and limitations

- Gradle and CMake evaluation are slow and version-sensitive; record supported versions.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: language-intelligence, security, integration-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-009 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(009): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: the focused project view (U7).** Ecosystem-specific node kinds, icons and context actions are contributed by the language module through the model; none is hard-coded in the shared shell. A .NET solution shows its projects and their contents, not the raw folder tree.
