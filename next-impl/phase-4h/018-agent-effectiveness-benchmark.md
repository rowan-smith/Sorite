# P4H-018 — Agent Effectiveness Benchmark

**Task identifier:** P4H-018. **Phase:** Phase 4H. **Priority:** P2. Requested by the owner on 2026-12-24 (ledger /docs/docs/roadmap/phase-4-validation.md#p4-034a-owner).

## Objective

Measure whether the same AI agent does identical engineering tasks better with Sorite access than without it. Specification: /docs/docs/roadmap/agent-effectiveness-benchmark.md.

## Dependencies

- Preparation (task manifest, hidden-test format, trial runner, deterministic layer): started in Phase 4 at the owner's request. It is outside the IDE runtime.
- Model-driven comparative runs: only after the owner's consent, authentication and cost decisions.

## Prepared (2026-12-24)

`tools/agent-bench/` holds the task manifest, hidden-check format, trial runner and scripted layer 1. What is missing is listed under "Not ready yet" in the specification.

## Requirements

- Use pinned models, repository revisions and toolchains, equivalent starting conditions, independent sessions, repeated trials and randomised arm order. Do not restrict the baseline artificially.
- Measure verified completion and correctness, hidden-test results and regressions, tokens and cost per successful task, time to a correct solution, file reads, retrieval and tool calls, failed attempts and interventions, capability utilisation, and process-tree memory and CPU.
- Keep deterministic tool effectiveness apart from model-driven effectiveness. Make no productivity claim without comparative evidence.
- Reuse the dogfooding corpus, the perf harness, the agent audit records and the shared capability registry. Add no overhead for ordinary users.

## Completion

Record the method, every run and its environment in the Phase 4H ledger. Performance numbers are advisory. Commit as `phase4h(018): …`.
