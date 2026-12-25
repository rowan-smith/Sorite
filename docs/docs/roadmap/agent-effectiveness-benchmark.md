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

## Prepared infrastructure {#infrastructure}

`tools/agent-bench/` (Python standard library only) is prepared. No model has been run through it.

| Part | What exists |
|---|---|
| Tasks | `tasks.toml`: statement, pinned source (a repository fixture or a corpus entry at its commit), hidden check, the repository's own tests, protected paths and time limit. Two starter tasks: a Python bug fix and a Rust signature change |
| Hidden checks | `tasks/<id>/hidden/`, copied only into the checking copy after the agent has ended, over anything of the same name. Protected paths are put back first, so a weakened test does not count |
| Proof of a task | `bench.py check --run`: the hidden check must fail on the start state and pass with `reference.patch`, and the repository's tests must pass both times |
| Trial order | `bench.py plan --trials N --seed S`: pairs of both arms, each in an order drawn from the seed |
| One trial | `bench.py trial`: a fresh start state, the agent's command, process-tree memory and CPU, its output, the files it changed, then the separate check |
| Shared folder | In the Sorite arm the adapter opens the agent's own trial folder ([how](../architecture/platform/external-agent-dogfooding.md#p4-034b)). Edits, renames, deletions and project changes are tested end to end with rust-analyzer ([evidence](./phase-4-validation.md#p4-034b-safeguards)). Both arms start from the same files, the marker included |
| Layer 1 | `bench.py layer1`: four scripted cases with known answers, one of them a refusal, through the development adapter's CLI |

Checks that call no model run with the other tool tests (`tools/ci/test_agent_bench.py`).

A trial that calls a model is refused unless the operator states that the owner approved it (`--owner-approved-model-run`) and names the exact model. The tool cannot check that statement. It never starts a model on its own.

First layer 1 run (2026-12-24, debug build, Linux VM with other builds running, 3 calls a case): all four cases were correct, 13 to 140 ms a call. These are advisory figures of a debug build. They say nothing about whether an agent works better with Sorite.

### Not ready yet

- **Tokens, cost, tool calls and capability use.** A trial records them as absent, because they come from the agent client's own records and no client is signed in here. Each client needs a reader.
- **Memory of the arms.** The sampler reads the tree twice a second from `/proc`, so it runs on Linux only and misses shorter peaks and processes that detach.
- **Isolation.** The agent's folder is separate from the hidden files, but this is not a sandbox. Model trials need a disposable container without this repository in it.
- **Coverage.** Two small tasks and four cases are enough to test the infrastructure, not to compare agents. Corpus tasks for diagnosis, features and multi-language changes are still to be written.
- **Statistics.** Pairs are planned and recorded, but the summary with medians and confidence intervals is not written.

### Readiness for model-driven comparisons (EM-016 follow-up, 2026-12-25)

Before layer 2, fix the independent-copy mismatch through P4-034B: the agent and Sorite must use the same explicitly authorised disposable trial workspace, with shared document revisions, watcher invalidations and semantic readiness. The default adapter's independent fixture copy remains suitable for deterministic tests, not for interactive model comparisons. Verify edits, renames, deletions and project configuration changes before claiming the semantic results match the agent's current code. Never use the canonical development checkout or a live user workspace. The trial runner owns the disposable directory and its cleanup; the adapter may not delete caller-owned data. Fail closed if root identity or freshness cannot be established.

Complete the prepared runner rather than introduce another harness. Record the actual client/model/version, permissions, capabilities offered and used, startup/index state, cold versus warm trial policy, shell/CLI/MCP transport, tool failures and interventions. Preserve equal ordinary baseline tools and execution/network permissions, pinned toolchains, budgets and starting snapshots. Do not combine CLI and MCP results as though they were identical model experiences. Collect input, cached input and output/reasoning usage only as reported by the client; unknown values stay unknown. Record pricing basis and all spent tokens/cost including failed trials and retries; divide aggregate cost by independently successful tasks, report no-success arms as such. Record end-to-end elapsed time and verification time separately; time to first verified success is unavailable unless independently observed. Keep process-tree measurements including adapter, IDE, language servers and model client, report detached-process/short-peak limitations and platform-specific metrics; no assumption of zero overhead.

Expand fresh bug-fix, refactor, diagnosis, feature and multi-language tasks with independent oracles, pinned fixtures and protected verification paths. Keep hidden tests, reference patches and evaluator code outside the agent's disposable container and inaccessible to both arms. Verify on a separate copy after the run with trusted tests, fixed toolchain and evaluator; neither agent-modified tests nor its own claims establish success. Preserve all failed/time-out/assisted runs, distinguish their outcomes, and use seeded randomised paired trials. Report per-task and per-arm success, paired differences, sample sizes, distributions and uncertainty appropriate to repeated tasks, not just successful runs; exploratory small samples do not establish superiority. Subsequent ablations may use the same harness after a sound baseline.

No model-run authority is added by this amendment. Obtain the existing authentication, explicit consent and cost approval first; no paid calls or uploads during deterministic preparation. Missing usage readers, workspace freshness, isolation or independent verification are blockers to claiming the corresponding model-driven metrics, not results to invent. Preserve no normal-runtime overhead.
