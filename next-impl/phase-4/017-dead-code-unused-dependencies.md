# P4-017 — Dead code, unused declarations and unused dependency analysis

**Task identifier:** P4-017. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P1.

## Objective

Report unused declarations, unreachable code and unused dependencies using authoritative tooling, with an honest account of what cannot be known.

## Relevant architectural context

Phase 4 spec 7; owner requirement for dead-code and unused-dependency analysis. Reflection, dynamic loading, public API surface and conditional compilation make absolute claims unsafe.

## Dependencies and prerequisites

P4-016; Phase 3 028.

## Existing implementation to inspect or reuse

Dependency graph from 028; reference queries from P4-011; ecosystem tools (for example compiler warnings, cargo-machete or udeps-style analysis, dotnet analysers, knip or depcheck, vulture, clang warnings, Gradle dependency analysis) to be evaluated.

## Functional requirements

- Unused imports, locals and private declarations from compilers and analysers (confirmed).
- Unused non-private declarations within the workspace from reference queries, labelled as possibly used externally, with entry-point and public-API configuration.
- Unused and undeclared dependencies per project from the best available ecosystem tool, with licence and maintenance review before adoption.
- Results as inspections with safe-delete and remove-dependency fixes through the reviewed transaction path.

## Architectural and integration requirements

- Uses the inspection framework; no separate UI.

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

- No whole-program reachability analysis written by Sorite.

## Required automated and manual tests

- Fixtures with reflection, test-only use, feature-gated code and re-exports to prove findings are labelled correctly.
- Real tools per ecosystem.

## Measurable acceptance criteria

- No finding in the reflection or conditional fixtures is labelled confirmed.
- Removing a reported unused dependency keeps each fixture building.

## Required documentation and ADR updates

- Compatibility matrices.
- limitations.md.

## Known risks and limitations

- False positives erode trust; conservative defaults.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: language-intelligence, integration-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-017 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(017): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: results in the Problems dock (U14),** labelled with what the analysis can and cannot know.

## Amendment 2026-12-18: P4-001 reconciliation

Delivered in Phase 3 012: unused imports and *Remove Unused Imports* through the servers' code actions. Everything else here remains.
