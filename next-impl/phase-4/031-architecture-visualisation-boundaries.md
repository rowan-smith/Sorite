# P4-031 — Architecture and dependency visualisation with boundary rules

**Task identifier:** P4-031. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P2.

## Objective

Visualise project, package and module dependencies and let a team declare and check architectural boundaries.

## Relevant architectural context

Owner brief section 6; assessed in differentiation.md. Uses the project and dependency graphs.

## Dependencies and prerequisites

P4-007, P4-016; Phase 3 028.

## Existing implementation to inspect or reuse

Dependency graph view from 028; inspection framework.

## Functional requirements

- Interactive graph of projects and packages with grouping, filtering, cycle highlighting and navigation to the declaring manifest or reference.
- Module-level view where the provider supplies import relations.
- Boundary rules in a workspace file (allowed and forbidden dependencies between named groups) with schema and completion.
- Violations reported as inspections with the offending edge, in the editor and in workspace runs.

## Architectural and integration requirements

- Graph rendering is lazy and virtualised; hidden views do no work.
- Rules are data; evaluation uses indexed edges.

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

- No diagram editing or code generation.
- No UML.

## Required automated and manual tests

- Large synthetic graph bounds.
- Rule evaluation fixtures.
- Accessibility of the graph view (keyboard and list alternative).

## Measurable acceptance criteria

- A 2,000-node graph opens within the advisory budget recorded in the ledger.
- Rule violations appear for the fixture and disappear when fixed.

## Required documentation and ADR updates

- guides.
- Schema registered with the shared schema registry.

## Known risks and limitations

- Graph usability on very large workspaces.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: end-to-end-testing, accessibility-testing, performance.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-031 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(031): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: a registered right tool window with contextual visibility; diagrams as editor-workspace tabs (U11).** Boundary violations appear in the Problems dock.
