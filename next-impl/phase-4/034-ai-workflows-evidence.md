# P4-034 — AI workflows grounded in deterministic evidence

**Task identifier:** P4-034. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P1.

## Objective

Deliver the repository-aware workflows, with every claim tied to evidence Sorite computed or marked as hypothesis.

## Relevant architectural context

Phase 4 spec 14.2; owner brief on evidence-driven assistance.

## Dependencies and prerequisites

P4-033, P4-030.

## Existing implementation to inspect or reuse

Existing chat, edit proposal and agent workflows; impact analysis; inspection explanations.

## Functional requirements

- Repository questions and architecture explanations citing symbols, files and graph edges that the user can open.
- Diagnostic and failure investigation using build, test and debugger state.
- Test generation and refactoring assistance that execute through the test runner and refactoring engine, reporting real outcomes.
- Multi-file change planning with a reviewed plan and reviewed edits.
- Code review of a change set combining deterministic findings (inspections, impact, affected tests) with model commentary, visibly separated.
- Documentation generation as reviewed edits.
- Every answer distinguishes measured or proven facts from model hypotheses.

## Architectural and integration requirements

- Workflows are compositions of existing tools; no workflow-specific backend.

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

- No autonomous commits, pushes or publication.

## Required automated and manual tests

- Fixture-driven workflow tests with the fake model; verification that cited evidence exists and is current.

## Measurable acceptance criteria

- In the fixture runs, every cited symbol or file resolves; fabricated citations are detected and flagged.

## Required documentation and ADR updates

- guides/ai.md.

## Known risks and limitations

- Model variability; acceptance uses deterministic fixtures and records that hosted models are not verified in CI.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: ai-integration, end-to-end-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-034 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(034): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
- **Review checkpoint: stop after this package.** Database (if approved), differentiation features and AI (028–034): security review of new data flows and owner confirmation of which experimental features stay enabled. Follow the checkpoint protocol in /next-impl/README.md and wait for the owner's approval before the next package.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). Workflows are data entries in the workflow registry (PF-015). No external protocol is selected.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: the AI right tool window and reviewed proposals in the editor workspace (U11, U8).** Evidence and hypothesis are visually distinct.

## Amendment 2026-12-12: agentic operation (ADRs 0076, 0077)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-operation.md, queue /next-impl/agentic/). This package runs after AG-012. Workflows use the AG-009 evidence records (observed, predicted, hypothesis with cited evidence ids) instead of defining their own; diagnoses that cite no current evidence are shown as unsupported. Workflows that operate the IDE run inside an agent session with an approved charter; none receives a standing or reusable charter (D10).

## Amendment 2026-12-12: unified agentic workbench (ADRs 0080, 0081, 0082)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-workbench.md#owner-decision-2026-12-12, queue /next-impl/agentic-workbench/). Workflows run from conversations and report plans, progress (ADR 0080 step progress) and results into the conversation and the Agents window. Answers render claims as observed, authoritative, derived or hypothesis (specification section 9); hypotheses cite evidence ids the core resolves.

## Amendment (2026-12-16): language extensions and inspectors

Source: [Language extensions and engineering inspectors](../../docs/docs/roadmap/language-extensions-inspectors.md) (readiness audit, owner request 2026-12-16).

- Deterministic evidence may cite inspector findings with their certainty (compiler-backed, heuristic, observed at runtime) and source; agents never trigger execution-backed inspection (provider translation, actual plans) without the user's approval through existing grants.
