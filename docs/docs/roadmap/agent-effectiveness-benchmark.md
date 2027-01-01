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
| Use of language servers, in the Sorite arm | The adapter's log of its calls: files opened for analysis, those about which no answer by meaning followed (an unnecessary start or wait), time spent waiting for a server, refusals, bytes of answers. Correct and other trials apart; unknown outside a container |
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
| Tasks | `tasks.toml`: statement, pinned source (a repository fixture or a corpus entry at its commit), hidden check, the repository's own tests, protected paths and time limit. Five small ones, one of each kind: a Python bug fix, a Rust signature change, a new Python module, a failing Rust test to explain and fix, and a rename across Rust and Python. Three in real projects: a cookie that goes wrong in Requests, a new flag through three layers of ripgrep, and a rename through its crates. A fault the project does not have is put in by `start.patch`, which the agent never sees |
| Hidden checks | `tasks/<id>/hidden/`, copied only into the checking copy after the agent has ended, over anything of the same name. Protected paths are put back first, so a weakened test does not count. A link the agent left in the way is removed, not written through |
| Proof of a task | `bench.py check --run`: the hidden check must fail on the start state and pass with `reference.patch`, and the repository's tests must pass both times |
| Trial order | `bench.py plan --trials N --seed S`: pairs of both arms, each in an order drawn from the seed |
| One trial | `bench.py trial`: a fresh start state, the agent's command, process-tree memory and CPU, its output, the files it changed, then the separate check |
| Shared folder | In the Sorite arm the adapter opens the agent's own trial folder ([how](../architecture/platform/external-agent-dogfooding.md#p4-034b)). Edits, renames, deletions and project changes are tested end to end with rust-analyzer ([evidence](./phase-4-validation.md#p4-034b-safeguards)). Both arms start from the same files, the marker included |
| Usage | `--client claude-code` reads tokens (new, cached and written to the cache, output), cost, turns, tool calls, denied and failed calls, the Sorite tools offered and used, and the client's version from its own `stream-json` output. The fields follow the [client's documentation](https://code.claude.com/docs/en/agent-sdk/cost-tracking). What it did not report is recorded as unknown, never as zero. The cost is the client's estimate, not a bill |
| Container | `--container IMAGE` with [`container/Dockerfile`](https://github.com/rowan-smith/Sorite/blob/main/tools/agent-bench/container/Dockerfile): pinned system, compiler and libraries. The agent sees its workspace, the statement and, in the Sorite arm, the two Sorite programs. No network, no rights, a system it cannot write to; `--network` and `--pass-env` are the operator's exceptions, and both are recorded. Measured from inside by `supervise.py` |
| Cold or warm | `--start warm` lets Sorite read the workspace once before the agent's time begins and keeps its finished index. What that took is recorded. Language servers start and build for the agent either way |
| Trust | `--trust` lets Sorite's language servers run. An agent with a shell can build in both arms, so a comparison without it holds Sorite back; the record says which it was |
| Agent elsewhere | `bench.py prepare` writes only the workspace and the statement, for a container without this repository. `bench.py judge` checks the folder that comes back |
| Comparison | `bench.py summary`: success rates with intervals, medians and quartiles, cost of all trials for each success, and Sorite-minus-baseline differences within pairs with resampled intervals. Failed, timed-out and assisted trials count. It refuses to mix models, client versions, revisions, machines, containers, MCP with CLI, or cold with warm. With fewer than 6 pairs, or a task with a single pair, it gives no interval and says so |
| Layer 1 | `bench.py layer1`: six scripted cases with known answers, one of them a refusal, through the development adapter's CLI, with the time and the size of each answer |

Checks that call no model run with the other tool tests (`tools/ci/test_agent_bench.py`).

A trial that calls a model is refused unless the operator states that the owner approved it (`--owner-approved-model-run`) and names the exact model. The tool cannot check that statement. It never starts a model on its own.

First layer 1 run (2026-12-24, debug build, Linux VM with other builds running, 3 calls a case): all four cases were correct, 13 to 140 ms a call. These are advisory figures of a debug build. They say nothing about whether an agent works better with Sorite.

### Not ready yet

- **Usage from a real run.** The reader was checked against the documented fields and against what version 2.1.358 prints when nobody is signed in. No model has answered, so the totals of a real run are untested. Other clients have no reader yet.
- **Why something was done.** The record shows which tool's answer first named each file the agent changed, and how many bytes every tool answered. Whether an answer was the reason stays a person's reading.
- **Memory of the arms.** The sampler reads the tree twice a second from `/proc`, so it runs on Linux only and misses shorter peaks and processes that detach.
- **The client's image and its network.** The container has no agent client and no network. Both follow after the approval of model runs: a client at a pinned version, and a network that reaches the provider and nothing else.
- **Coverage.** Eight tasks, three of them in real projects (Requests, ripgrep). That is enough to try the method, not to say much about other languages: C#, Java, C++ and TypeScript have no large task yet.

### Readiness for model-driven comparisons (EM-016 follow-up, 2026-12-25)

Before layer 2, fix the independent-copy mismatch through P4-034B: the agent and Sorite must use the same explicitly authorised disposable trial workspace, with shared document revisions, watcher invalidations and semantic readiness. The default adapter's independent fixture copy remains suitable for deterministic tests, not for interactive model comparisons. Verify edits, renames, deletions and project configuration changes before claiming the semantic results match the agent's current code. Never use the canonical development checkout or a live user workspace. The trial runner owns the disposable directory and its cleanup; the adapter may not delete caller-owned data. Fail closed if root identity or freshness cannot be established.

Complete the prepared runner rather than introduce another harness. Record the actual client/model/version, permissions, capabilities offered and used, startup/index state, cold versus warm trial policy, shell/CLI/MCP transport, tool failures and interventions. Preserve equal ordinary baseline tools and execution/network permissions, pinned toolchains, budgets and starting snapshots. Do not combine CLI and MCP results as though they were identical model experiences. Collect input, cached input and output/reasoning usage only as reported by the client; unknown values stay unknown. Record pricing basis and all spent tokens/cost including failed trials and retries; divide aggregate cost by independently successful tasks, report no-success arms as such. Record end-to-end elapsed time and verification time separately; time to first verified success is unavailable unless independently observed. Keep process-tree measurements including adapter, IDE, language servers and model client, report detached-process/short-peak limitations and platform-specific metrics; no assumption of zero overhead.

Expand fresh bug-fix, refactor, diagnosis, feature and multi-language tasks with independent oracles, pinned fixtures and protected verification paths. Keep hidden tests, reference patches and evaluator code outside the agent's disposable container and inaccessible to both arms. Verify on a separate copy after the run with trusted tests, fixed toolchain and evaluator; neither agent-modified tests nor its own claims establish success. Preserve all failed/time-out/assisted runs, distinguish their outcomes, and use seeded randomised paired trials. Report per-task and per-arm success, paired differences, sample sizes, distributions and uncertainty appropriate to repeated tasks, not just successful runs; exploratory small samples do not establish superiority. Subsequent ablations may use the same harness after a sound baseline.

No model-run authority is added by this amendment. Obtain the existing authentication, explicit consent and cost approval first; no paid calls or uploads during deterministic preparation. Missing usage readers, workspace freshness, isolation or independent verification are blockers to claiming the corresponding model-driven metrics, not results to invent. Preserve no normal-runtime overhead.

## The pilot, proposed for approval {#pilot-proposal}

Written on 2027-01-01. The owner approved **preparing** it ([decision](./phase-4h-validation.md#p4h-018-pilot)). **No run has been made, and none is made before the owner approves this section.**

| Point | Proposal |
|---|---|
| Model | Claude Opus 5.6, exactly `claude-opus-5-6`, effort `medium` (the model's default), no replacement model. If the provider answers with another one, the run counts as invalid and is kept |
| Client | Claude Code 2.1.358, pinned, without a person (`claude -p --bare`), so that no settings, skills or memory of anybody get in. Both arms have its shell, reading and editing. Only the Sorite arm also gets Sorite's tools, over MCP |
| Sign-in | An API key made for this in the Claude Console, in a workspace of its own, deleted afterwards. Not a personal subscription |
| Where | The prepared container, on a computer of the owner with Docker. A key in the cloud environment would be readable by everyone who uses that environment, so that is the second choice |
| Tasks | `requests-redirect-cookie` (find and fix a fault, Python) and `ripgrep-min-filesize` (a feature through three layers, Rust). Each in both arms, twice: eight runs, one after the other, in an order drawn from a recorded seed |
| Start | Warm: Sorite has read the project before the agent's time begins. What that cost is recorded apart. One preparation without a model is measured cold |
| Time | 20 and 40 minutes at most for a run, so 4 hours at most altogether |

**Cost.** [Prices on 2027-01-01](https://platform.claude.com/docs/en/about-claude/pricing), for a million tokens: 4 USD input, 5 USD written to the five-minute cache (8 for an hour), 0.20 USD read from it, 20 USD output. The amounts for one run are **assumed, not measured**:

| For one run | Low | High |
|---|---|---|
| Read from the cache | 1 million, 0.20 USD | 5 million, 1.00 USD |
| Written to the cache | 60,000, 0.30 USD | 150,000, 1.20 USD |
| Output | 15,000, 0.30 USD | 50,000, 1.00 USD |
| **Together** | **0.80 USD** | **3.20 USD** |

Eight runs: **about 6 to 26 USD**. Replacing this guess by a measurement is one purpose of the pilot.

**Limits on spending:**

1. Each run ends at 4 USD by the client's own count (`--max-budget-usd 4`). The client [estimates, and can go somewhat over](https://code.claude.com/docs/en/cli-reference).
2. **The one that holds:** 40 USD of prepaid credit for an account or workspace used for nothing else, with automatic top-up off. When it is used up, requests are refused.
3. No run is repeated automatically. After the first two, their cost is compared with the table, and the pilot stops if the rest would not fit.

**What leaves the computer:** the two task statements, and whatever the agent reads of Requests (Apache 2.0) and ripgrep (MIT or Unlicense), both public, with the output of its commands. In the Sorite arm also the descriptions and answers of Sorite's tools about those projects. Not Sorite's source, the hidden checks, the solutions or any other file. This model needs the provider to keep requests for 30 days.

**Kept:** every run, also failed, ended or incomplete ones, with everything listed under [Measures](#measures). Eight runs show whether the method works and what it costs. They show no gain in productivity.

**Still to be built after approval, before the first run:** the image with the client, a network that reaches only the provider, and a test without a key that proves both.
