---
name: performance
description: Investigate or improve latency, memory, startup, throughput and background resource use.
---
# performance

- Define a representative workload, environment, baseline and target before changing code. Distinguish cold/warm startup, idle/active CPU, input latency, indexing and total process-tree memory; avoid double-counting shared memory.
- Measure end-to-end responsiveness and tail latency (e.g. p95/p99 where sample size supports it), not just microbenchmarks. Record hardware, OS, versions, dataset, commands, sample count and variability.
- Profile first; identify bottlenecks. Prefer incremental computation, bounded caches, lazy activation, batching and cancellation. Avoid duplicated state, polling and unnecessary allocations.
- Protect correctness, security and UI responsiveness. Compare before/after under equivalent conditions; disclose trade-offs and regressions.
- Add reproducible benchmark or regression coverage when justified. Store readable methodology and summaries under /docs/docs/; keep raw generated outputs out of documentation and Git by default.
- Never invent measurements or assert speedups from theoretical reasoning. Mark unmeasured hypotheses explicitly.

- Performance targets, budgets and regression reports are advisory, not required CI checks. Never fail or block a merge, deployment or release because of benchmark thresholds or benchmark job failure. Keep automated benchmark reporting separate from hard correctness gates. Prepare a reproducible human-reviewed performance assessment before releases; the maintainer decides what to do with findings.
