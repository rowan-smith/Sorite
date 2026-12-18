# P4-027 — Predictive debugging extensions

**Task identifier:** P4-027. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P1.

## Objective

Extend prediction with exception and nullability forecasts, state and lifecycle warnings, explanations and breakpoint suggestions, keeping observed, static and speculative results distinct.

## Relevant architectural context

Phase 4 spec 12. Prediction is Sorite's existing differentiator (ADR 0023; Phase 3 020 covers six ecosystems conservatively).

## Dependencies and prerequisites

Phase 3 020; P4-016, P4-026.

## Existing implementation to inspect or reuse

Prediction engine and per-language evaluators; architecture/prediction.md.

## Functional requirements

- Potential exception and null-dereference prediction along the modelled path, using observed runtime values plus provider static analysis facts.
- Branch outcome and variable state summaries for the rest of the current function within bounds.
- Resource lifecycle and invalid-state warnings where the provider reports them.
- An explanation for every prediction listing its inputs and their class: observed, static analysis, speculative.
- Suggested breakpoints at the first point where prediction becomes unknown.

## Architectural and integration requirements

- Bounded computation on the prediction worker, cancelled on resume, step or edit.
- No expression evaluation, stepping or state change without explicit authorisation.

## Performance and resource requirements

- Prediction must not add measurable latency to a step; record step latency with and without it.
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

- No AI dependence.

## Required automated and manual tests

- Controlled programs per language comparing predictions with actual execution, including the unknown paths.
- No-side-effect verification.

## Measurable acceptance criteria

- No prediction is shown without its class.
- Measured false prediction rate on the controlled programs is recorded.

## Required documentation and ADR updates

- architecture/prediction.md.
- Compatibility matrices.

## Known risks and limitations

- Over-reaching predictions damage trust; unknown is the default.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: language-intelligence, unit-testing, property-based-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-027 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(027): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
- **Review checkpoint: stop after this package.** Editor, testing, profiling and debugging maturity (023–027): regression review against Phase 3 behaviour and updated measurements. Follow the checkpoint protocol in /next-impl/README.md and wait for the owner's approval before the next package.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: the prediction section of the Debugger workspace and inline in the editor (U14).** Observed, static and speculative stay distinct.

## Amendment 2026-12-12: agentic operation (ADRs 0076, 0077)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-operation.md, queue /next-impl/agentic/). This package runs after AG-012. Exception and nullability forecasts, warnings and breakpoint suggestions are Predicted evidence records in the AG-009 evidence model (observed, predicted, hypothesis), not a second evidence type. Breakpoint suggestions are offered to the person; an agent may set one only as an agent-owned, unconditional breakpoint within its charter.
