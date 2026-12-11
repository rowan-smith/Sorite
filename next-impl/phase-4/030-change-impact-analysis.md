# P4-030 — Change-impact, API and dependency-upgrade analysis

**Task identifier:** P4-030. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P1.

## Objective

Show what a change is likely to affect before committing or refactoring: dependent code, public API and contract changes, affected tests, and the effect of a dependency upgrade.

## Relevant architectural context

Owner brief section 6; assessed in differentiation.md. Proceeds in the scope the owner confirmed after P4-001's verification. Builds only on delivered graphs: references (P4-011), projects (P4-007), dependencies (Phase 3 028), tests (P4-024) and VCS diffs.

## Dependencies and prerequisites

P4-011, P4-024; Phase 3 007, 028, 029.

## Existing implementation to inspect or reuse

VCS diff services; reference and project graph queries; test impact from P4-024.

## Functional requirements

- For the working changes, a selection of commits or a pending refactoring preview: changed symbols, their dependents by project, affected tests, and each item's basis and confidence class.
- Public API and contract change detection through existing ecosystem tools where they exist (for example semver and API-compatibility checkers, OpenAPI and protobuf diff tools), evaluated for licence and accuracy; otherwise a declaration-level diff labelled approximate.
- Dependency upgrade preview: version change, changelog and advisory links from the package sources already integrated, usages of the package's symbols in the workspace, and API differences where a tool can compute them.
- An entry point in the commit and refactoring previews; nothing runs unless opened.

## Architectural and integration requirements

- A query layer over existing indexes; no new store.

## Performance and resource requirements

- Analysis is on demand, cancellable and bounded by change size.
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

- No blocking of commits.
- No claims of completeness.

## Required automated and manual tests

- Corpus-based validation: compare predicted impact with actual build and test breakage for recorded historical changes; record precision and recall.

## Measurable acceptance criteria

- Precision and recall on the corpus sample are published in the ledger.
- Every item shows its basis.

## Required documentation and ADR updates

- guides.
- differentiation.md outcome.

## Known risks and limitations

- Approximate graphs produce noise; ship behind an experimental flag until the measured quality satisfies the owner.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: language-intelligence, performance, integration-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-030 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(030): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: an impact section of the version-control tool window before commit, and a bottom-dock tab for refactoring impact (U10, U14).**
