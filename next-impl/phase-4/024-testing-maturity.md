# P4-024 — Testing maturity: persistent discovery, history and impacted tests

**Task identifier:** P4-024. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P1.

## Objective

Make test discovery persistent and incremental, keep evidence-based history, and identify tests likely affected by a change.

## Relevant architectural context

Phase 4 spec 11; differentiation candidate "affected tests". Phase 3 026 and 027 deliver the explorer, coverage and opt-in continuous testing.

## Dependencies and prerequisites

P4-004, P4-007, P4-011; Phase 3 026, 027.

## Existing implementation to inspect or reuse

Test explorer model and providers; coverage store; index coordinator.

## Functional requirements

- A test index: persisted discovery, incremental rediscovery from file and project changes, without running tests in restricted folders.
- Bounded result history with durations; a flaky indicator computed only from recorded pass and fail flips on unchanged code, shown with its evidence.
- Coverage history and comparison between runs; overlays.
- Test and source navigation both ways.
- Impacted tests for a change set from, in order of trust: per-test coverage data where recorded, the project and reference graphs, and naming conventions; each suggestion labelled with its basis and never presented as complete.
- Configurable continuous testing using the impacted set.

## Architectural and integration requirements

- One shared implementation; providers contribute discovery and per-test coverage capability.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- History and coverage are private local data with retention controls.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No automatic test execution by default.

## Required automated and manual tests

- Real frameworks in six ecosystems.
- Impact selection validated on the corpus by comparing with full runs and recording missed tests.

## Measurable acceptance criteria

- The miss rate of impacted-test selection on the corpus is measured and published in the ledger with its basis.
- Flaky marks appear only with recorded evidence.

## Required documentation and ADR updates

- guides for testing.
- Compatibility matrices.

## Known risks and limitations

- Impact selection without per-test coverage is approximate; the UI must say so.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: integration-testing, language-intelligence, performance.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-024 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(024): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: the Tests tool window and the bottom dock (U14).**
