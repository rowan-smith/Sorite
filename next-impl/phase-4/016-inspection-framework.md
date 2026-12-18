# P4-016 — Inspection framework, profiles and workspace-wide analysis

**Task identifier:** P4-016. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P1.

## Objective

Give inspections one framework: profiles, severities, project overrides, suppressions, explanations, previewed and batch fixes, and incremental workspace-wide runs.

## Relevant architectural context

Phase 4 spec 7. Phase 3 012 delivers inspections, severities and reviewable fixes for open documents from providers and linters.

## Dependencies and prerequisites

P4-004, P4-007, P4-013.

## Existing implementation to inspect or reuse

ide-core diagnostics store and Phase 3 012 inspection code; task problem matchers.

## Functional requirements

- An inspection registry with stable ids, categories, default severity, explanation text and source (compiler, analyser, linter, Sorite).
- Profiles at user, workspace and project level with inheritance, import and export.
- Suppression by the mechanism the language defines (comment, attribute, configuration file), applied as a reviewed edit.
- Workspace-wide analysis as an explicit, cancellable run using provider batch analysis or build-integrated analysers; incremental re-analysis from the coordinator.
- Fix preview, single and batch application through the refactoring engine; batch fixes limited to fixes the provider marks safe.
- Findings carry a certainty: confirmed by the compiler or analyser, or heuristic.

## Architectural and integration requirements

- Sorite hosts and coordinates existing analysers (for example Clippy, Roslyn analysers, Ruff, ESLint, clang-tidy, Error Prone or equivalents) rather than writing its own.
- Results are bounded per project and paged.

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

- No Sorite-authored universal analyser.

## Required automated and manual tests

- Profile precedence.
- Suppression round trips per language.
- Batch fix with conflicts.
- Real analysers per ecosystem.

## Measurable acceptance criteria

- One profile change alters severities in editor, Problems view and workspace run consistently.
- Heuristic findings are visibly distinct from confirmed ones.

## Required documentation and ADR updates

- guides for inspections.
- Compatibility matrices: inspection rows.

## Known risks and limitations

- Workspace-wide runs are expensive; never automatic.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: language-intelligence, integration-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-016 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(016): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: the Inspections tab of the Problems dock (U14); inspection profiles as a settings page under Editor, with language pages contributed by modules (U16).** Filter and group by project or file; batch fixes preview through the refactoring preview.

## Amendment (2026-12-16): language extensions and inspectors

Source: [Language extensions and engineering inspectors](../../docs/docs/roadmap/language-extensions-inspectors.md) (readiness audit, owner request 2026-12-16).

- Host the async and threading analysers that already exist (for example the Roslyn threading analysers, Clippy's async lints, ESLint promise rules) as the static half of the **Async Inspector**; findings keep the confirmed or heuristic certainty.
- Findings must be addressable as stable ids so inspector views and agents (P4-033/034) consume them without re-running analysis.

## Amendment (2026-12-16): owner decisions on language extensions and inspectors

Source: [Language extensions and engineering inspectors, section 6a](../../docs/docs/roadmap/language-extensions-inspectors.md#6a-owner-decisions-2026-12-16).

- **D-7:** static deadlock prediction is research only. Prefer narrow concurrency inspections with demonstrable correctness (for example a blocking call inside an async method that the analyser confirms).

## Amendment 2026-12-18: P4-001 reconciliation

Delivered in Phase 3: inspection profiles, severities, project rules and path suppressions over language-server diagnostics (`ide-core` `inspections.rs`), and the engineering inspectors of the language-extensions work (SQL plan, embedded SQL and regular expressions). Remaining here: explanations, previewed and batch fixes, and incremental workspace-wide runs.
