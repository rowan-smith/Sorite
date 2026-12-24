---
title: Agent Effectiveness Benchmark
---

# Sorite Agent Effectiveness Benchmark (specification)

Requested by the owner on 2026-12-24, when P4-034A was accepted ([ledger](./phase-4-validation.md#p4-034a-owner)). Planned as [P4H-018](./phase-4h.md#amendment-2026-12-24-agent-effectiveness-benchmark). This page specifies the benchmark. It claims no result.

## Question

Does the same AI agent, doing the same engineering task, do better with Sorite's capabilities than without them? And at what cost in tokens, time and machine resources?

## Arms

- **Baseline.** The agent with its ordinary tools (shell, file reads and edits, search), not restricted beyond what it would normally have.
- **Sorite.** The same agent, model, prompt and tools, plus Sorite's capabilities through the existing external-agent seam: the dev-only MCP adapter (ADR 0112), or the same-dispatch CLI where MCP is unavailable.

Everything else stays equal: pinned model and version, pinned repository revision, toolchains, container image, starting state, budgets and wall-clock limits. Each trial is an independent session. Trials are repeated, and the arm order is randomised.

## Tasks

Taken from the existing dogfooding corpus (`tools/perf/corpus.py`, the CI and full tiers) and the Phase 4 dogfooding scenarios. Each task has a written statement, a pinned revision, and **hidden tests** the agent never sees. Kinds:
- bug fixes with a failing hidden test;
- cross-file refactors (renames, moves, signature changes);
- feature additions to an existing project model;
- diagnosis from a failing build, test or debugger session;
- multi-language changes (cross-language references).

## Measures

| Measure | Source |
|---|---|
| Task completed and correct, verified independently | Hidden tests plus a scripted correctness check, run outside the agent's session |
| Regressions | The repository's own tests before and after, plus the hidden tests |
| Tokens in and out, and cost per successful task | The agent client's usage records |
| Time to a correct solution | Session timestamps up to the first passing verification |
| File reads, context retrieval, tool calls | Agent transcripts; Sorite's agent audit records (AG-009 evidence) in the Sorite arm |
| Failed attempts and human interventions | Transcripts; any intervention ends the trial as assisted |
| Capability utilisation | Which Sorite capabilities were called, how often, and whether their results were used |
| Process-tree memory and CPU | The existing perf harness sampler (`sorite-perf` process-tree PSS and CPU), for both arms, including language servers |

## Two layers

1. **Deterministic tool effectiveness.** Scripted, model-free runs of the same capability calls: correctness against the corpus's known answers, latency, resource cost. Reproducible, so it can run in CI as advisory evidence.
2. **Model-driven development effectiveness.** Real agent sessions as described above. This layer needs consent, authenticated model access and a cost decision from the owner before it runs. Until then, only preliminary dogfooding evidence is recorded, and it is labelled as such.

No productivity improvement is claimed without comparative evidence from layer 2.

## Infrastructure and boundaries

- It reuses the dogfooding corpus, the perf harness, the agent audit records and the shared capability registry. There is no second tool catalogue.
- It runs outside the normal IDE runtime: a separate harness and the dev-only adapter. There is no code path, setting or overhead for ordinary users.
- Statistics: per-task paired comparison over repeated trials, medians with spread, and confidence intervals for success rates. Every run, including failed ones, is reported. Each run records its environment, model version and revisions.

## Preparation now

- Task statement and hidden-test format, and a task manifest alongside the corpus manifest.
- A trial runner that sets up the pinned state, starts the chosen arm, samples resources and collects transcripts and audit records, then runs verification separately.
- Layer 1 scripted runs over the P4-034A capability set.
