# P4H-018 — Agent Effectiveness Benchmark

**Task identifier:** P4H-018. **Phase:** Phase 4H. **Priority:** P2. Requested by the owner on 2026-12-24 (ledger /docs/docs/roadmap/phase-4-validation.md#p4-034a-owner).

## Objective

Measure whether the same AI agent does identical engineering tasks better with Sorite access than without it. Specification: /docs/docs/roadmap/agent-effectiveness-benchmark.md.

## Dependencies

- Preparation (task manifest, hidden-test format, trial runner, deterministic layer): started in Phase 4 at the owner's request. It is outside the IDE runtime.
- Model-driven comparative runs: only after the owner's consent, authentication and cost decisions.

## State (2026-12-31)

**Prepared; blocked on the owner's approval of model runs.** What exists and how it was checked: /docs/docs/roadmap/phase-4h-validation.md#p4h-018. What the approval must settle: `#p4h-018-owner` there. P4H-019 and P4H-017 do not wait for it.

Left to do after the approval: the client's image and network, the pilot, the comparative runs, and the measurements of repeated instructions and prompt caches.

## Requirements

- Use pinned models, repository revisions and toolchains, equivalent starting conditions, independent sessions, repeated trials and randomised arm order. Do not restrict the baseline artificially.
- Measure verified completion and correctness, hidden-test results and regressions, tokens and cost per successful task, time to a correct solution, file reads, retrieval and tool calls, failed attempts and interventions, capability utilisation, and process-tree memory and CPU.
- Keep deterministic tool effectiveness apart from model-driven effectiveness. Make no productivity claim without comparative evidence.
- Reuse the dogfooding corpus, the perf harness, the agent audit records and the shared capability registry. Add no overhead for ordinary users.

## Completion

Record the method, every run and its environment in the Phase 4H ledger. Performance numbers are advisory. Commit as `phase4h(018): …`.

## Amendment 2026-12-24: shared trial workspace and preparation (owner)

Source: ledger extension-management-validation.md#em-016-owner.

- Before any model-driven evaluation, the client and Sorite must work on the **same** authorised, disposable trial workspace, not on copies that diverge. Reuse the existing watching, revisions, invalidation and semantic readiness.
- Test that an agent's edits, renames, deletions and project configuration changes show in the next Sorite queries.
- Never expose the canonical checkout, the hidden tests or a private workspace.
- Keep extending the deterministic layer, and prepare token, cost and tool-usage collection for each client, paired statistics and independent verification.
- Model-driven runs still need authentication, consent and a cost decision. Deterministic tool tests support no productivity claim.

## Amendment 2026-12-25: evaluation readiness

Complete the canonical benchmark specification's readiness requirements before layer 2: shared disposable trial root (P4-034B), deterministic freshness/isolation tests, independent evaluator outside agent container, client-specific usage/cost/tool-call readers, explicit cold/warm and transport conditions, full-tree resources, expanded tasks and paired statistics including failures and uncertainty. Reuse tools/agent-bench and existing perf infrastructure; absent metrics stay unknown. Record unresolved prerequisites rather than start model trials without the existing approval.

## Amendment 2026-12-25: size of answers

Found by using Sorite on its own repository ([ledger](/docs/docs/roadmap/phase-4-validation.md#persistent-cli)): `sorite.project_info` returned over 30 KiB and cannot be narrowed to a project or a summary. Add that before comparative runs, since answer size is one of the measures. Report results of CLI use and MCP use apart.

## Amendment 2026-12-26: carried from AG-019 and AW-014 (owner)

Source: /docs/docs/roadmap/agentic-operation-validation.md#ag-019-owner, /docs/docs/roadmap/agentic-workbench-validation.md#aw-014-owner.

- The independent comparisons of agents with and without Sorite belong here. The approvals for consent, authentication and cost stay as they are.

## Amendment 2026-12-26: repeated instructions (owner)

Measure what the instructions of an agent run (AW-015) cost at every step, and how well the prompt cache of each provider works for them, from the usage the provider reports. Do not invent savings, and never summarise reviewed instructions silently. Model runs still need authentication, consent and a cost decision.

## Amendment 2026-12-27: open parts of Phase 4

From /docs/docs/roadmap/phase-4-validation.md#p4-043-assigned.

- Edges of a graph in an answer, and running a generated test, are measured before anything is built (P4-034).
- Chosen instructions are on in product builds since 2026-12-27: their repeated tokens, prompt caches and effect on tasks are measured here, after the separate approval of model runs.

## Amendment 2027-01-01: the pilot (owner)

Source: /docs/docs/roadmap/phase-4h-validation.md#p4h-017-decided, rules in #p4h-018-pilot there. **Approved: preparation only.** Before any paid request, present for a separate approval: the exact model and version, client and sign-in, proposed tasks, estimated cost, an enforceable spending limit, and what source is shared. Keep ordinary development tools in both arms. Record failures, timeouts and incomplete runs. The pilot validates the method and the cost, not productivity. Anthropic's prompt cache may be tried as an experiment only after the pilot has measured how well agents do.
